//! A concurrently resizable RAII quota pool.
//!
//! The whole state of a [`Pool`] (capacity and used amount) is packed into a
//! single `AtomicUsize`, so acquiring, releasing, resizing, exchanging and
//! taking a snapshot are linearizable without locks and without heap
//! allocation.

use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The largest capacity a [`Pool`] can hold.
pub const MAX_LIMIT: usize = usize::MAX >> (usize::BITS / 2);

/// Number of bits reserved for each half of the packed state word.
const HALF: u32 = usize::BITS / 2;

/// Mask selecting the "used" half of the packed state word.
const USED_MASK: usize = MAX_LIMIT;

/// Failure of [`Pool::new`] and [`Pool::resize`].
#[derive(Debug, PartialEq, Eq)]
pub enum ResizeError {
    /// The requested capacity exceeds [`MAX_LIMIT`].
    TooLarge,
    /// The requested capacity is below the amount currently in use.
    InUse(usize),
}

/// A quota pool that can be shared between threads.
pub struct Pool {
    /// Packed `(limit << HALF) | used`; the invariant `used <= limit` always
    /// holds, so no arithmetic can ever borrow across the two halves.
    state: AtomicUsize,
}

/// An RAII quota token; dropping it releases exactly the units it still holds.
pub struct Permit<'a> {
    pool: &'a Pool,
    units: usize,
}

#[inline]
fn encode(limit: usize, used: usize) -> usize {
    (limit << HALF) | used
}

#[inline]
fn decode(state: usize) -> (usize, usize) {
    (state >> HALF, state & USED_MASK)
}

impl Pool {
    /// Create a pool with `limit` capacity and zero usage.
    pub fn new(limit: usize) -> Result<Self, ResizeError>
    where
        Self: Sized,
    {
        if limit > MAX_LIMIT {
            return Err(ResizeError::TooLarge);
        }
        Ok(Pool {
            state: AtomicUsize::new(encode(limit, 0)),
        })
    }

    /// Borrow `units` of quota.
    ///
    /// `acquire(0)` always yields `None`. For a positive amount the call fails
    /// only if some actually observed state did not have enough free quota.
    pub fn acquire(&self, units: usize) -> Option<Permit<'_>> {
        if units == 0 {
            return None;
        }
        loop {
            let s = self.state.load(Ordering::SeqCst);
            let (limit, used) = decode(s);
            // `used <= limit`, and `units > limit - used` never overflows.
            if units > limit - used {
                return None;
            }
            let next = encode(limit, used + units);
            if self
                .state
                .compare_exchange(s, next, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
            {
                return Some(Permit { pool: self, units });
            }
        }
    }

    /// Change the capacity, keeping the used amount.
    ///
    /// Fails without touching the state when the used amount does not fit.
    pub fn resize(&self, limit: usize) -> Result<(), ResizeError> {
        if limit > MAX_LIMIT {
            return Err(ResizeError::TooLarge);
        }
        loop {
            let s = self.state.load(Ordering::SeqCst);
            let (_, used) = decode(s);
            if used > limit {
                return Err(ResizeError::InUse(used));
            }
            if self
                .state
                .compare_exchange(s, encode(limit, used), Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
            {
                return Ok(());
            }
        }
    }

    /// Observe `(capacity, used)` as one atomic instant.
    pub fn snapshot(&self) -> (usize, usize) {
        decode(self.state.load(Ordering::SeqCst))
    }

    /// Atomically hand back `give` and take out one new token per `want` entry.
    ///
    /// The whole operation is a single linearizable step: either every old
    /// token is invalidated and the new ones are created, or nothing changes
    /// and the input array is handed back untouched.
    pub fn exchange<'a, const N: usize, const M: usize>(
        &'a self,
        give: [Permit<'a>; N],
        want: [usize; M],
    ) -> Result<[Permit<'a>; M], [Permit<'a>; N]> {
        // Every handed back token, including zero-sized ones, must belong to
        // this very pool instance.
        let mut give_sum: usize = 0;
        for i in 0..N {
            let (same, units) = {
                let p = &give[i];
                (
                    std::ptr::eq(self as *const Pool, p.pool as *const Pool),
                    p.units,
                )
            };
            if !same {
                return Err(give);
            }
            match give_sum.checked_add(units) {
                Some(v) => give_sum = v,
                None => return Err(give),
            }
        }

        // Every requested amount must be strictly positive.
        let mut want_sum: usize = 0;
        for i in 0..M {
            let units = want[i];
            if units == 0 {
                return Err(give);
            }
            match want_sum.checked_add(units) {
                Some(v) => want_sum = v,
                None => return Err(give),
            }
        }

        // Single linearization point: release `give`, then check capacity for
        // `want`, all against one observed state.
        loop {
            let s = self.state.load(Ordering::SeqCst);
            let (limit, used) = decode(s);
            // `give_sum <= used`: those tokens are alive in our hands.
            let freed = match used.checked_sub(give_sum) {
                Some(v) => v,
                None => return Err(give),
            };
            if want_sum > limit - freed {
                return Err(give);
            }
            let next = encode(limit, freed + want_sum);
            if self
                .state
                .compare_exchange(s, next, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
            {
                break;
            }
        }

        // The old tokens are invalidated; their drop must not run.
        let _invalidated = ManuallyDrop::new(give);
        Ok(want.map(|units| Permit { pool: self, units }))
    }
}

impl<'a> Permit<'a> {
    /// Number of units this token currently holds.
    pub fn units(&self) -> usize {
        self.units
    }

    /// Split off exactly `units` into a new token.
    ///
    /// `0` or more than the token holds leaves `self` untouched and fails.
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

    /// Move every unit of `other` into `self`.
    ///
    /// Only tokens of the same pool instance can be merged; on failure `other`
    /// is handed back unchanged and `self` keeps its amount. Splitting and
    /// merging never touch the pool's accounting.
    pub fn merge(&mut self, other: Permit<'a>) -> Result<(), Permit<'a>> {
        if !std::ptr::eq(self.pool as *const Pool, other.pool as *const Pool) {
            return Err(other);
        }
        match self.units.checked_add(other.units) {
            Some(total) => {
                // `other` is consumed without releasing its units.
                let _consumed = ManuallyDrop::new(other);
                self.units = total;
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
        // `used >= units` for every live token, so this only ever touches the
        // "used" half of the packed word and is a single linearizable step.
        self.pool.state.fetch_sub(self.units, Ordering::SeqCst);
    }
}

/// Borrow several permits in the caller's own control flow.
///
/// 