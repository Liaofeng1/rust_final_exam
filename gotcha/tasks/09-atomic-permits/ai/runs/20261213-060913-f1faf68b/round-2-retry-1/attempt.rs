//! 可并发调整的 RAII 配额池。
//!
//! * [`Pool`]：配额池，全部状态保存在**单个** `AtomicUsize` 中（容量占低位、占用占高位），
//!   无互斥锁、无堆分配，可在线程间共享。
//! * [`Permit`]：RAII 令牌，析构时归还其仍持有的单位，可跨线程移动。
//! * [`Pool::acquire`]、[`Pool::resize`]、[`Pool::snapshot`]、[`Pool::exchange`]
//!   以及令牌析构都是可线性化的原子操作，任何时刻都满足“占用量 ≤ 容量”。
//! * [`with_permits!`]：在调用者自己的控制流中批量借用不同池的配额。

use std::sync::atomic::{AtomicUsize, Ordering};

/// 池容量的上限：状态字中容量与占用各占一半比特位。
pub const MAX_LIMIT: usize = usize::MAX >> (usize::BITS / 2);

/// 状态字中每个字段（容量 / 占用）占用的比特数。
const HALF: u32 = usize::BITS / 2;

/// 把 `(容量, 占用)` 编码进一个 `usize`。
#[inline]
const fn encode(limit: usize, used: usize) -> usize {
    // 两个分量都 <= MAX_LIMIT，因此互不覆盖。
    (used << HALF) | limit
}

/// 把状态字解码成 `(容量, 占用)`。
#[inline]
const fn decode(state: usize) -> (usize, usize) {
    (state & MAX_LIMIT, state >> HALF)
}

/// 创建或调整容量失败的原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResizeError {
    /// 请求的容量超过了 [`MAX_LIMIT`]。
    TooLarge,
    /// 当前占用量（括号中的值）高于请求的新容量。
    InUse(usize),
}

/// 可并发使用的配额池。
pub struct Pool {
    /// `encode(limit, used)`：容量在低位，占用在高位。
    state: AtomicUsize,
}

impl Pool {
    /// 创建容量为 `limit`、占用为零的池；容量可以为零。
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

    /// 借用 `units` 单位配额，返回 RAII 令牌。
    ///
    /// `units == 0` 或某个真实观测到的可用量不足时返回 `None`，否则必然成功。
    pub fn acquire(&self, units: usize) -> Option<Permit<'_>> {
        if units == 0 {
            return None;
        }
        let mut state = self.state.load(Ordering::Acquire);
        loop {
            let (limit, used) = decode(state);
            let avail = match limit.checked_sub(used) {
                Some(avail) => avail,
                // 不变量 `used <= limit` 万一被破坏，也绝不回绕。
                None => return None,
            };
            if units > avail {
                return None;
            }
            // used + units <= limit <= MAX_LIMIT，不会溢出；极大请求量已在上面被拒绝。
            let new_state = encode(limit, used + units);
            match self.state.compare_exchange_weak(
                state,
                new_state,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return Some(Permit { pool: self, units }),
                Err(actual) => state = actual,
            }
        }
    }

    /// 把容量调整为 `limit`。
    ///
    /// 仅当当前占用量不超过新容量时成功，否则返回 [`ResizeError::InUse`] 并保持状态不变。
    pub fn resize(&self, limit: usize) -> Result<(), ResizeError> {
        if limit > MAX_LIMIT {
            return Err(ResizeError::TooLarge);
        }
        let mut state = self.state.load(Ordering::Acquire);
        loop {
            let (_, used) = decode(state);
            if used > limit {
                return Err(ResizeError::InUse(used));
            }
            let new_state = encode(limit, used);
            match self.state.compare_exchange_weak(
                state,
                new_state,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return Ok(()),
                Err(actual) => state = actual,
            }
        }
    }

    /// 同一瞬间的 `(容量, 已占用)`。
    pub fn snapshot(&self) -> (usize, usize) {
        let (limit, used) = decode(self.state.load(Ordering::Acquire));
        (limit, used)
    }

    /// 原子地把 `give` 里的一组令牌换成按 `want` 顺序持有的新令牌。
    ///
    /// 仅当 `give` 的每枚令牌（含零单位令牌）都来自本池、`want` 的每个数量都为正，
    /// 并且归还 `give` 之后有足够的容量时才成功。成功时旧令牌失效（不重复释放），
    /// 占用量变为 `used - give 合计 + want 合计`。失败时原样返回输入数组，池状态不变。
    ///
    /// 整个操作对并发的 `acquire` / `resize` / `exchange` / `snapshot` 而言是单个可线性化操作。
    /// `N` 与 `M` 可以为零，因此同一个接口也支持批量获取与批量释放。
    pub fn exchange<'a, const N: usize, const M: usize>(
        &'a self,
        give: [Permit<'a>; N],
        want: [usize; M],
    ) -> Result<[Permit<'a>; M], [Permit<'a>; N]> {
        // 1. 每枚 give 令牌（包括零单位令牌）都必须来自本池。
        if !give.iter().all(|p| same_pool(p.pool, self)) {
            return Err(give);
        }

        // 2. 计量 give 的单位总数。
        let mut give_total = 0usize;
        let mut bad = false;
        for p in &give {
            match give_total.checked_add(p.units) {
                Some(v) => give_total = v,
                None => {
                    bad = true;
                    break;
                }
            }
        }
        if bad {
            return Err(give);
        }

        // 3. want 的每项都要为正，且合计不溢出 usize。
        let mut want_total = 0usize;
        for &w in &want {
            if w == 0 {
                bad = true;
                break;
            }
            match want_total.checked_add(w) {
                Some(v) => want_total = v,
                None => {
                    bad = true;
                    break;
                }
            }
        }
        if bad {
            return Err(give);
        }

        // 4. 单次 CAS 完成“归还 give + 借出 want”，中途不会被别人插入观察。
        let mut state = self.state.load(Ordering::Acquire);
        loop {
            let (limit, used) = decode(state);
            if give_total > used {
                return Err(give);
            }
            let new_used = match (used - give_total).checked_add(want_total) {
                Some(v) => v,
                None => return Err(give),
            };
            if new_used > limit {
                return Err(give);
            }
            let new_state = encode(limit, new_used);
            match self.state.compare_exchange_weak(
                state,
                new_state,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => {
                    // 旧令牌全部失效：不再由它们释放配额。
                    std::mem::forget(give);
                    return Ok(want.map(|units| Permit { pool: self, units }));
                }
                Err(actual) => state = actual,
            }
        }
    }

    /// 归还 `units` 单位配额。
    fn release(&self, units: usize) {
        if units > 0 {
            // 不变量保证 `used >= units`，因此不会向低位（容量）借位。
            self.state.fetch_sub(units << HALF, Ordering::AcqRel);
        }
    }
}

/// RAII 配额令牌：析构时自动归还其仍持有的单位。
pub struct Permit<'a> {
    pool: &'a Pool,
    units: usize,
}

impl<'a> Permit<'a> {
    /// 当前令牌持有的单位数。
    pub fn units(&self) -> usize {
        self.units
    }

    /// 拆出恰好 `units` 单位的新令牌，本令牌减去同样的数量。
    ///
    /// `units == 0` 或超过本令牌持有量时返回 `None`，本令牌不变；
    /// 允许拆走全部，留下零单位的本令牌。拆分不改变池的占用量。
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

    /// 把 `other` 并入本令牌。
    ///
    /// 仅当两者来自同一个池实例时成功，此时 `other` 的数量转给本令牌；
    /// 失败时把 `other` 原样从 `Err` 返回，本令牌不变。合并不改变池的占用量。
    pub fn merge(&mut self, other: Permit<'a>) -> Result<(), Permit<'a>> {
        if !same_pool(self.pool, other.pool) {
            return Err(other);
        }
        let units = other.units;
        // 单位已转给本令牌，不能让 other 在析构时再释放一次。
        std::mem::forget(other);
        self.units += units;
        Ok(())
    }
}

impl Drop for Permit<'_> {
    fn drop(&mut self) {
        self.pool.release(self.units);
    }
}

/// 两个令牌是否绑定到同一个池实例。
#[inline]
fn same_pool(a: &Pool, b: &Pool) -> bool {
    std::ptr::eq(a as *const Pool, b as *const Pool)
}

/// [`with_permits!`] 内部使用的分支标记。
#[doc(hidden)]
pub enum __Outcome<T> {
    __Ok(T),
    __Fail,
}

/// [`with_permits!`] 内部使用：把 `Option` 换成 [`__Outcome`]。
#[doc(hidden)]
pub fn __opt<T>(value: Option<T>) -> __Outcome<T> {
    match value {
        Some(value) => __Outcome::__Ok(value),
        None => __Outcome::__Fail,
    }
}

/// 在调用者控制流中批量借用不同池的配额。
///
/// 