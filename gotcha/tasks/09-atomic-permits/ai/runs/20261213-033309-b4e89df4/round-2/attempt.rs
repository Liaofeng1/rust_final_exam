use std::sync::atomic::{AtomicUsize, Ordering};

pub const MAX_LIMIT: usize = usize::MAX >> (usize::BITS / 2);

// state = (used << SHIFT) | limit  —— 单个 AtomicUsize 同时保存容量与占用
const SHIFT: usize = (usize::BITS / 2) as usize;
const LOW_MASK: usize = MAX_LIMIT;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum ResizeError {
    TooLarge,
    InUse(usize),
}

#[derive(Debug)]
pub struct Pool {
    state: AtomicUsize,
}

#[derive(Debug)]
pub struct Permit<'a> {
    pool: &'a Pool,
    units: usize,
}

#[inline]
const fn encode(limit: usize, used: usize) -> usize {
    (used << SHIFT) | limit
}

#[inline]
const fn decode(state: usize) -> (usize, usize) {
    (state & LOW_MASK, state >> SHIFT)
}

#[inline]
fn same_pool(a: &Pool, b: &Pool) -> bool {
    std::ptr::eq(a as *const Pool, b as *const Pool)
}

fn sum_permits(list: &[Permit<'_>]) -> Option<usize> {
    let mut total = 0usize;
    for p in list {
        total = total.checked_add(p.units)?;
    }
    Some(total)
}

fn sum_units(list: &[usize]) -> Option<usize> {
    let mut total = 0usize;
    for &w in list {
        total = total.checked_add(w)?;
    }
    Some(total)
}

impl Pool {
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

    pub fn acquire(&self, units: usize) -> Option<Permit<'_>> {
        if units == 0 {
            return None;
        }
        let mut cur = self.state.load(Ordering::Acquire);
        loop {
            let (limit, used) = decode(cur);
            let avail = limit.saturating_sub(used);
            if units > avail {
                return None;
            }
            // used + units <= limit <= MAX_LIMIT，不会溢出
            let next = encode(limit, used + units);
            match self
                .state
                .compare_exchange_weak(cur, next, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(_) => return Some(Permit { pool: self, units }),
                Err(actual) => cur = actual,
            }
        }
    }

    pub fn resize(&self, limit: usize) -> Result<(), ResizeError> {
        if limit > MAX_LIMIT {
            return Err(ResizeError::TooLarge);
        }
        let mut cur = self.state.load(Ordering::Acquire);
        loop {
            let (_, used) = decode(cur);
            if used > limit {
                return Err(ResizeError::InUse(used));
            }
            let next = encode(limit, used);
            match self
                .state
                .compare_exchange_weak(cur, next, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(_) => return Ok(()),
                Err(actual) => cur = actual,
            }
        }
    }

    pub fn snapshot(&self) -> (usize, usize) {
        let (limit, used) = decode(self.state.load(Ordering::Acquire));
        (limit, used)
    }

    pub fn exchange<'a, const N: usize, const M: usize>(
        &'a self,
        give: [Permit<'a>; N],
        want: [usize; M],
    ) -> Result<[Permit<'a>; M], [Permit<'a>; N]> {
        let all_own = give.iter().all(|p| same_pool(p.pool, self));
        let all_positive = want.iter().all(|&w| w > 0);
        if !all_own || !all_positive {
            return Err(give);
        }

        let give_total = sum_permits(&give);
        let want_total = sum_units(&want);
        let (give_total, want_total) = match (give_total, want_total) {
            (Some(g), Some(w)) => (g, w),
            _ => return Err(give),
        };

        let mut cur = self.state.load(Ordering::Acquire);
        loop {
            let (limit, used) = decode(cur);
            if give_total > used {
                return Err(give);
            }
            let after = used - give_total;
            if want_total > limit.saturating_sub(after) {
                return Err(give);
            }
            let next = encode(limit, after + want_total);
            match self
                .state
                .compare_exchange_weak(cur, next, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(_) => break,
                Err(actual) => cur = actual,
            }
        }

        // 一次 CAS 完成全部归还与占用；旧令牌不得再释放
        std::mem::forget(give);
        Ok(want.map(|u| Permit { pool: self, units: u }))
    }

    fn release(&self, units: usize) {
        if units == 0 {
            return;
        }
        let mut cur = self.state.load(Ordering::Relaxed);
        loop {
            let (limit, used) = decode(cur);
            let next = encode(limit, used.saturating_sub(units));
            match self
                .state
                .compare_exchange_weak(cur, next, Ordering::AcqRel, Ordering::Relaxed)
            {
                Ok(_) => return,
                Err(actual) => cur = actual,
            }
        }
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

    pub fn merge(&mut self, other: Permit<'a>) -> Result<(), Permit<'a>> {
        if !same_pool(self.pool, other.pool) {
            return Err(other);
        }
        let total = match self.units.checked_add(other.units) {
            Some(t) => t,
            None => return Err(other),
        };
        self.units = total;
        std::mem::forget(other);
        Ok(())
    }
}

impl<'a> PartialEq for Permit<'a> {
    fn eq(&self, other: &Self) -> bool {
        self.units == other.units && same_pool(self.pool, other.pool)
    }
}

impl<'a> Eq for Permit<'a> {}

impl<'a> Drop for Permit<'a> {
    fn drop(&mut self) {
        self.pool.release(self.units);
    }
}
