//! 可并发调整的 RAII 配额池。
//!
//! 池的全部配额状态保存在**一个** `AtomicUsize` 中：高半字存放容量，低半字存放已占用量。
//! 不使用互斥锁、不使用堆分配；获取、释放、调整、交换、快照都以单字 CAS 为线性化点。

use std::mem;
use std::sync::atomic::{AtomicUsize, Ordering};

/// 单个池允许的最大容量（容量与占用量各占半个机器字）。
pub const MAX_LIMIT: usize = usize::MAX >> (usize::BITS / 2);

#[derive(Debug, PartialEq, Eq)]
pub enum ResizeError {
    /// 请求的容量超过 `MAX_LIMIT`。
    TooLarge,
    /// 当前占用量超过请求的新容量，携带失败时观察到的占用量。
    InUse(usize),
}

/// 状态字中每个半字的位宽。
const HALF: u32 = usize::BITS / 2;
/// 低半字掩码（恰好等于 `MAX_LIMIT`）。
const USED_MASK: usize = MAX_LIMIT;

#[inline(always)]
fn pack(limit: usize, used: usize) -> usize {
    (limit << HALF) | used
}

#[inline(always)]
fn unpack(state: usize) -> (usize, usize) {
    (state >> HALF, state & USED_MASK)
}

/// 配额池：可在线程间共享，容量可在线调整。
#[derive(Debug)]
pub struct Pool {
    state: AtomicUsize,
}

/// RAII 配额令牌：销毁时自动归还其仍持有的单位。
#[derive(Debug)]
pub struct Permit<'a> {
    pool: &'a Pool,
    units: usize,
}

impl Pool {
    /// 创建容量为 `limit` 的池，初始占用量为零。
    pub fn new(limit: usize) -> Result<Self, ResizeError> {
        if limit > MAX_LIMIT {
            return Err(ResizeError::TooLarge);
        }
        Ok(Pool {
            state: AtomicUsize::new(pack(limit, 0)),
        })
    }

    /// 借取 `units` 单位配额。
    ///
    /// `units == 0` 返回 `None`；正数请求仅在某个实际观察到的状态中可用量不足时返回
    /// `None`，否则成功占用（即使请求量极大也只会安全地判为不足）。
    pub fn acquire(&self, units: usize) -> Option<Permit<'_>> {
        if units == 0 {
            return None;
        }
        let mut state = self.state.load(Ordering::SeqCst);
        loop {
            let (limit, used) = unpack(state);
            let available = limit.saturating_sub(used);
            if units > available {
                // 实际观察到的状态可用量不足。
                return None;
            }
            // units <= available <= limit - used，故不会溢出。
            let next = pack(limit, used + units);
            match self
                .state
                .compare_exchange(state, next, Ordering::SeqCst, Ordering::SeqCst)
            {
                Ok(_) => return Some(Permit { pool: self, units }),
                Err(actual) => state = actual,
            }
        }
    }

    /// 调整容量。仅当当前占用量不超过新容量时成功；失败不改变任何状态。
    pub fn resize(&self, limit: usize) -> Result<(), ResizeError> {
        if limit > MAX_LIMIT {
            return Err(ResizeError::TooLarge);
        }
        let mut state = self.state.load(Ordering::SeqCst);
        loop {
            let (_, used) = unpack(state);
            if used > limit {
                return Err(ResizeError::InUse(used));
            }
            match self
                .state
                .compare_exchange(state, pack(limit, used), Ordering::SeqCst, Ordering::SeqCst)
            {
                Ok(_) => return Ok(()),
                Err(actual) => state = actual,
            }
        }
    }

    /// 同一瞬间的 `(容量, 已占用)`。
    pub fn snapshot(&self) -> (usize, usize) {
        unpack(self.state.load(Ordering::SeqCst))
    }

    /// 原子地交回 `give` 中的令牌并按 `want` 领取新令牌。
    ///
    /// 仅当 `give` 的每一枚令牌（含零单位令牌）都来自本池、`want` 的每个数量都为正、
    /// 各自求和不溢出，且交回后仍有足够容量时成功。成功时旧令牌失效；失败时原样返回
    /// `give`，不改变任何池的占用量。`N`、`M` 可以为零，故同一接口支持批量获取与释放。
    pub fn exchange<'a, const N: usize, const M: usize>(
        &'a self,
        give: [Permit<'a>; N],
        want: [usize; M],
    ) -> Result<[Permit<'a>; M], [Permit<'a>; N]> {
        // ---- 校验阶段：完全不触碰任何池的状态 ----
        let all_from_self = give.iter().all(|p| std::ptr::eq(p.pool, self));
        if !all_from_self {
            return Err(give);
        }

        let all_positive = want.iter().all(|&w| w > 0);
        if !all_positive {
            return Err(give);
        }

        let released = give.iter().try_fold(0usize, |acc, p| acc.checked_add(p.units));
        let wanted = want.iter().try_fold(0usize, |acc, &w| acc.checked_add(w));
        let (released, wanted) = match (released, wanted) {
            (Some(r), Some(w)) => (r, w),
            // 计量和超出 usize 可表示范围。
            _ => return Err(give),
        };

        // ---- 单字 CAS：归还与领取一次性完成 ----
        let mut state = self.state.load(Ordering::SeqCst);
        let mut done = false;
        loop {
            let (limit, used) = unpack(state);
            let used_after = match used.checked_sub(released) {
                Some(v) => v,
                None => break,
            };
            if wanted > limit.saturating_sub(used_after) {
                // 交回后容量仍然不足。
                break;
            }
            let next = pack(limit, used_after + wanted);
            match self
                .state
                .compare_exchange(state, next, Ordering::SeqCst, Ordering::SeqCst)
            {
                Ok(_) => {
                    done = true;
                    break;
                }
                Err(actual) => state = actual,
            }
        }

        if !done {
            return Err(give);
        }

        let new_permits = want.map(|units| Permit { pool: self, units });
        // 旧令牌已被新状态取代：其单位只释放一次，不得再触发归还。
        mem::forget(give);
        Ok(new_permits)
    }
}

impl<'a> Permit<'a> {
    /// 当前令牌持有的单位数。
    pub fn units(&self) -> usize {
        self.units
    }

    /// 从当前令牌拆出恰好 `units` 单位。
    ///
    /// `units == 0` 或超过当前持量时返回 `None` 且当前令牌不变；允许拆走全部，
    /// 留下零单位的当前令牌。拆分不影响池的占用量。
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

    /// 合并同一池实例的令牌。
    ///
    /// 成功时对方的单位转给当前令牌；失败（不同池）时原样返还对方令牌，当前令牌不变。
    /// 合并不影响池的占用量。
    pub fn merge(&mut self, other: Permit<'a>) -> Result<(), Permit<'a>> {
        if !std::ptr::eq(self.pool, other.pool) {
            return Err(other);
        }
        match self.units.checked_add(other.units) {
            Some(total) => {
                self.units = total;
                // 对方令牌已并入当前令牌，其单位只归还一次。
                mem::forget(other);
                Ok(())
            }
            None => Err(other),
        }
    }
}

impl<'a> Drop for Permit<'a> {
    fn drop(&mut self) {
        let units = self.units;
        if units == 0 {
            return;
        }
        let _ = self
            .pool
            .state
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |state| {
                let (limit, used) = unpack(state);
                used.checked_sub(units).map(|new_used| pack(limit, new_used))
            });
    }
}
