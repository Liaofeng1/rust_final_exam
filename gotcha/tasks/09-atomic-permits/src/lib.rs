#![forbid(unsafe_code)]

use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

const SHIFT: u32 = usize::BITS / 2;
pub const MAX_LIMIT: usize = usize::MAX >> SHIFT;

#[derive(Debug, PartialEq, Eq)]
pub enum ResizeError {
    TooLarge,
    InUse(usize),
}

pub struct Pool {
    state: AtomicUsize,
}

pub struct Permit<'a> {
    pool: &'a Pool,
    units: usize,
}

impl Pool {
    pub fn new(limit: usize) -> Result<Self, ResizeError> {
        if limit > MAX_LIMIT {
            return Err(ResizeError::TooLarge);
        }
        Ok(Self {
            state: AtomicUsize::new(limit << SHIFT),
        })
    }

    pub fn acquire(&self, units: usize) -> Option<Permit<'_>> {
        if units == 0 {
            return None;
        }
        let mut old = self.state.load(SeqCst);
        loop {
            let (limit, used) = (old >> SHIFT, old & MAX_LIMIT);
            if units > limit - used {
                return None;
            }
            match self
                .state
                .compare_exchange_weak(old, old + units, SeqCst, SeqCst)
            {
                Ok(_) => return Some(Permit { pool: self, units }),
                Err(actual) => old = actual,
            }
        }
    }

    pub fn resize(&self, limit: usize) -> Result<(), ResizeError> {
        if limit > MAX_LIMIT {
            return Err(ResizeError::TooLarge);
        }
        let mut old = self.state.load(SeqCst);
        loop {
            let used = old & MAX_LIMIT;
            if used > limit {
                return Err(ResizeError::InUse(used));
            }
            let new = (limit << SHIFT) | used;
            match self.state.compare_exchange_weak(old, new, SeqCst, SeqCst) {
                Ok(_) => return Ok(()),
                Err(actual) => old = actual,
            }
        }
    }

    pub fn snapshot(&self) -> (usize, usize) {
        let state = self.state.load(SeqCst);
        (state >> SHIFT, state & MAX_LIMIT)
    }
}

impl<'a> Permit<'a> {
    pub fn units(&self) -> usize {
        self.units
    }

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

    pub fn merge(&mut self, mut other: Permit<'a>) -> Result<(), Permit<'a>> {
        if !std::ptr::eq(self.pool, other.pool) {
            return Err(other);
        }
        self.units += other.units;
        other.units = 0;
        Ok(())
    }
}

impl Drop for Permit<'_> {
    fn drop(&mut self) {
        self.pool.state.fetch_sub(self.units, SeqCst);
    }
}

impl Pool {
    pub fn exchange<'a, const N: usize, const M: usize>(
        &'a self,
        mut give: [Permit<'a>; N],
        want: [usize; M],
    ) -> Result<[Permit<'a>; M], [Permit<'a>; N]> {
        if give.iter().any(|p| !std::ptr::eq(p.pool, self)) || want.contains(&0) {
            return Err(give);
        }
        let Some(requested) = want.iter().try_fold(0usize, |n, &v| n.checked_add(v)) else {
            return Err(give);
        };
        let released: usize = give.iter().map(Permit::units).sum();
        let mut state = self.state.load(SeqCst);
        loop {
            let (limit, used) = (state >> SHIFT, state & MAX_LIMIT);
            let retained = used - released;
            if requested > limit - retained {
                return Err(give);
            }
            let next = (limit << SHIFT) | (retained + requested);
            match self
                .state
                .compare_exchange_weak(state, next, SeqCst, SeqCst)
            {
                Err(actual) => state = actual,
                Ok(_) => {
                    for p in &mut give {
                        p.units = 0;
                    }
                    return Ok(want.map(|units| Permit { pool: self, units }));
                }
            }
        }
    }
}

#[macro_export]
macro_rules! with_permits {
    (@take => $body:block) => { ::core::option::Option::Some($body) };
    (@take let $binding:pat = ($pool:expr, $units:expr); $($rest:tt)*) => {
        match ($pool).acquire($units) {
            ::core::option::Option::Some($binding) => $crate::with_permits!(@take $($rest)*),
            ::core::option::Option::None => ::core::option::Option::None,
        }
    };
    ($(let $binding:pat = ($pool:expr,$units:expr);)* => $body:block else $fail:block) => {
        match $crate::with_permits!(@take $(let $binding=($pool,$units);)* => $body) {
            ::core::option::Option::Some(value) => value,
            ::core::option::Option::None => $fail,
        }
    };
}
