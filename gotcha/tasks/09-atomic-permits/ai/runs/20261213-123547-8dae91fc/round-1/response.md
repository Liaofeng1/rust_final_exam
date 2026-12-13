```rust
//! Concurrently resizable, RAII based quota pool.
//!
//! The complete quota state of a [`Pool`] lives in one `AtomicUsize`: the high
//! half of the word holds the capacity, the low half the number of units that
//! are currently handed out.  Acquiring, releasing, resizing, taking a snapshot
//! and exchanging a whole group of tokens therefore commit with a single atomic
//! load or a single successful read-modify-write, which makes them linearizable
//! without locks and without heap allocation.

use std::mem::{self, ManuallyDrop};
use std::ptr;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The largest capacity a [`Pool`] may be created or resized to.
pub const MAX_LIMIT: usize = usize::MAX >> (usize::BITS / 2);

/// Bits reserved for each half of the packed state word.
const SHIFT: u32 = usize::BITS / 2;

/// Mask selecting the low half ("units in use") of the packed state word.
const MASK: usize = MAX_LIMIT;

/// Reason why creating or resizing a [`Pool`] failed.
#[derive(Debug, PartialEq, Eq)]
pub enum ResizeError {
    /// The requested capacity exceeds [`MAX_LIMIT`].
    TooLarge,
    /// The pool currently holds more units than the requested capacity;
    /// the payload is the amount in use at the observed instant.
    InUse(usize),
}

/// A quota pool that may be shared between threads.
pub struct Pool {
    /// `(capacity << SHIFT) | units_in_use`.
    state: AtomicUsize,
}

/// RAII token: the units it still holds are returned to the pool on drop,
/// exactly once.
pub struct Permit<'a> {
    pool: &'a Pool,
    units: usize,
}

#[inline]
fn unpack(state: usize) -> (usize, usize) {
    (state >> SHIFT, state & MASK)
}

#[inline]
fn pack(limit: usize, used: usize) -> usize {
    debug_assert!(limit <= MAX_LIMIT && used <= MAX_LIMIT);
    (limit << SHIFT) | used
}

impl Pool {
    /// Creates a pool with the given capacity and zero units in use.
    pub fn new(limit: usize) -> Result<Self, ResizeError> {
        if limit > MAX_LIMIT {
            return Err(ResizeError::TooLarge);
        }
        Ok(Pool {
            state: AtomicUsize::new(pack(limit, 0)),
        })
    }

    /// Borrows `units` from the pool.
    ///
    /// `acquire(0)` is always `None`.  A positive request returns `None` only
    /// after some actually observed state did not have that much free
    /// capacity; otherwise the request succeeds, however large it is.
    pub fn acquire(&self, units: usize) -> Option<Permit<'_>> {
        if units == 0 {
            return None;
        }
        loop {
            let state = self.state.load(Ordering::Acquire);
            let (limit, used) = unpack(state);
            // `used <= limit` is an invariant of the pool.
            if units > limit - used {
                return None;
            }
            let next = pack(limit, used + units);
            if self
                .state
                .compare_exchange_weak(state, next, Ordering::AcqRel, Ordering::Relaxed)
                .is_ok()
            {
                return Some(Permit { pool: self, units });
            }
        }
    }

    /// Changes the capacity of the pool.
    ///
    /// Succeeds only when the amount currently in use fits in `limit`; the
    /// state is left untouched on failure.
    pub fn resize(&self, limit: usize) -> Result<(), ResizeError> {
        if limit > MAX_LIMIT {
            return Err(ResizeError::TooLarge);
        }
        loop {
            let state = self.state.load(Ordering::Acquire);
            let used = state & MASK;
            if used > limit {
                return Err(ResizeError::InUse(used));
            }
            let next = pack(limit, used);
            if self
                .state
                .compare_exchange_weak(state, next, Ordering::AcqRel, Ordering::Relaxed)
                .is_ok()
            {
                return Ok(());
            }
        }
    }

    /// Reads `(capacity, units in use)` as one consistent snapshot.
    pub fn snapshot(&self) -> (usize, usize) {
        unpack(self.state.load(Ordering::Acquire))
    }

    /// Atomically hands back `give` and borrows the amounts listed in `want`.
    ///
    /// The whole swap is a single linearizable step: no other thread can grab
    /// the units that are returned nor observe a half applied exchange.
    ///
    /// It succeeds only if every token in `give` (including zero unit ones)
    /// belongs to this pool, every entry of `want` is positive and the pool
    /// has room for the wanted amounts after the given ones have been
    /// returned.  Any arithmetic that does not fit into `usize` also fails.
    ///
    /// On success the old tokens are invalidated and one new token per entry of
    /// `want` is returned.  On failure the input array is handed back
    /// untouched - same order, same pools, same unit counts - and the pool
    /// state is unchanged.
    pub fn exchange<'a, const N: usize, const M: usize>(
        &'a self,
        give: [Permit<'a>; N],
        want: [usize; M],
    ) -> Result<[Permit<'a>; M], [Permit<'a>; N]> {
        // `give` must never be dropped by this function: on failure the tokens
        // go back to the caller as they are, on success they are invalidated
        // without returning their units a second time.
        let give = ManuallyDrop::new(give);

        let mut given = 0usize;
        for i in 0..N {
            let (pool, units) = (give[i].pool, give[i].units);
            if !ptr::eq(pool, self) {
                return Err(ManuallyDrop::into_inner(give));
            }
            given = match given.checked_add(units) {
                Some(total) => total,
                None => return Err(ManuallyDrop::into_inner(give)),
            };
        }

        let mut wanted = 0usize;
        for i in 0..M {
            if want[i] == 0 {
                return Err(ManuallyDrop::into_inner(give));
            }
            wanted = match wanted.checked_add(want[i]) {
                Some(total) => total,
                None => return Err(ManuallyDrop::into_inner(give)),
            };
        }

        loop {
            let state = self.state.load(Ordering::Acquire);
            let (limit, used) = unpack(state);

            let after_return = match used.checked_sub(given) {
                Some(v) => v,
                None => return Err(ManuallyDrop::into_inner(give)),
            };
            let after_acquire = match after_return.checked_add(wanted) {
                Some(v) => v,
                None => return Err(ManuallyDrop::into_inner(give)),
            };
            if after_acquire > limit {
                return Err(ManuallyDrop::into_inner(give));
            }

            let next = pack(limit, after_acquire);
            if self
                .state
                .compare_exchange_weak(state, next, Ordering::AcqRel, Ordering::Relaxed)
                .is_ok()
            {
                // `give` is deliberately dropped as a `ManuallyDrop`, i.e. the
                // old tokens are gone without releasing anything.
                return Ok(want.map(|units| Permit { pool: self, units }));
            }
        }
    }
}

impl<'a> Permit<'a> {
    /// Number of units this token currently holds.
    pub fn units(&self) -> usize {
        self.units
    }

    /// Moves exactly `units` from this token into a fresh one.
    ///
    /// `n == 0` or a request larger than what is left returns `None` and
    /// leaves `self` unchanged.  Splitting off everything is allowed and
    /// leaves a zero unit token behind.  The pool's accounting is not touched.
    pub fn split(&mut self, units: usize) -> Option<Permit<'a>> {
        if units == 0 || units > self.units {
            return None;
        }
        self.units -= units;
        Some(Permit {
            pool: self.pool,
            units,
        })
    }

    /// Adds everything `other` holds to `self`.
    ///
    /// Only tokens of the same pool instance can be merged.  On failure `other`
    /// is handed back unchanged and `self` keeps its units.  The pool's
    /// accounting is not touched.
    pub fn merge(&mut self, other: Permit<'a>) -> Result<(), Permit<'a>> {
        if !ptr::eq(self.pool, other.pool) {
            return Err(other);
        }
        // Tokens of one pool can never hold more than `MAX_LIMIT` units
        // together, so this cannot overflow; checked arithmetic keeps the
        // invariant explicit.
        match self.units.checked_add(other.units) {
            Some(units) => {
                self.units = units;
                mem::forget(other);
                Ok(())
            }
            None => Err(other),
        }
    }
}

impl<'a> Drop for Permit<'a> {
    fn drop(&mut self) {
        if self.units == 0 {
            return;
        }
        let units = self.units;
        loop {
            let state = self.pool.state.load(Ordering::Acquire);
            let (limit, used) = unpack(state);
            let next = pack(limit, used.saturating_sub(units));
            if self
                .pool
                .state
                .compare_exchange_weak(state, next, Ordering::AcqRel, Ordering::Relaxed)
                .is_ok()
            {
                break;
            }
        }
    }
}

/// Borrows permits from one or more pools inside the caller's own control flow.
///
/// The macro takes zero or more `let <pat> = (<pool expr>, <units expr>);`
/// clauses followed by `=> { <success block> } else { <failure block> }`.
///
/// * Clauses are evaluated strictly left to right, the pool expression before
///   the unit expression, each exactly once.  Earlier bindings are visible to
///   later expressions and to the success block.
/// * The first `acquire` that returns `None` stops all further evaluation; the
///   failure block runs exactly once, and only after every token acquired so
///   far has left its scope.
/// * When everything is acquired, the success block runs exactly once and may
///   move the tokens out; whatever is not moved is released at the end.
/// * The value of the macro expression is the value of the block that ran.
///
/// `?`, `return`, `break` and `continue` keep their usual meaning inside the
/// pool expressions, the unit expressions and both blocks, and any exit
/// releases the tokens that are still held.
#[macro_export]
macro_rules! with_permits {
    // ---- internal: collect the `let` clauses, left to right ----
    (@scan [$($acc:tt)*] let $pat:pat = $args:tt ; $($rest:tt)*) => {
        $crate::with_permits!(@scan [$($acc)* ($pat = $args ;)] $($rest)*)
    };

    // ---- internal: clauses collected, build the nested scopes ----
    (@scan [$($acc:tt)*] => $ok:block else $err:block $(;)?) => {
        match $crate::with_permits!(@emit [$ok] $($acc)*) {
            ::std::option::Option::Some(__value) => __value,
            ::std::option::Option::None => $err,
        }
    };

    (@scan $($bad:tt)*) => {
        {
            ::std::compile_error!(
                "with_permits!: expected `let <name> = (<pool>, <units>);` clauses followed by `=> { .. } else { .. }`"
            )
        }
    };

    // ---- internal: innermost scope: run the success block ----
    (@emit [$ok:block]) => {
        ::std::option::Option::Some({ $ok })
    };

    // ---- internal: one scope per clause, outermost clause first ----
    (@emit [$ok:block] ($pat:pat = ($pool:expr, $units:expr) ;) $($rest:tt)*) => {
        {
            let __pool = $pool;
            let __units = $units;
            match __pool.acquire(__units) {
                ::std::option::Option::Some($pat) => $crate::with_permits!(@emit [$ok] $($rest)*),
                ::std::option::Option::None => ::std::option::Option::None,
            }
        }
    };

    (@emit $($bad:tt)*) => {
        {
            ::std::compile_error!(
                "with_permits!: expected `let <name> = (<pool>, <units>);` clauses followed by `=> { .. } else { .. }`"
            )
        }
    };

    // ---- public entry point ----
    ($($tokens:tt)*) => {
        $crate::with_permits!(@scan [] $($tokens)*)
    };
}
```