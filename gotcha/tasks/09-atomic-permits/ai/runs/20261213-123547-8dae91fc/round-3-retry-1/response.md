```rust
//! 可并发调整的 RAII 配额池。
//!
//! 池的全部配额状态保存在**一个** `AtomicUsize` 中：
//! 低 `usize::BITS/2` 位存放容量 `limit`，高位存放已占用量 `used`。
//! 两者都不超过 [`MAX_LIMIT`]，因此编码不会重叠。
//! 获取 / 释放 / 调整 / 交换 / 快照都是对这一个字的单条原子操作，
//! 从而都是可线性化的，并且任何时刻都满足 `used <= limit`。
//!
//! [`Permit`] 是 RAII 令牌：销毁时把它仍持有的单位数一次性还给池；
//! `split` / `merge` 只在令牌之间搬运单位，不改变池的占用量。
//!
//! [`with_permits!`] 允许在调用者自己的控制流里批量借用多个池的配额。

use core::mem::ManuallyDrop;
use core::sync::atomic::{AtomicUsize, Ordering};

/// 池容量（同时也是单枚令牌持有量）的上限。
pub const MAX_LIMIT: usize = usize::MAX >> (usize::BITS / 2);

/// 状态字中低半部分的位数。
const HALF: u32 = usize::BITS / 2;
/// 低半部分的模（`used` 字段的进位）。
const BASE: usize = 1usize << HALF;
/// 低半部分的掩码（等于 `MAX_LIMIT`）。
const MASK: usize = BASE - 1;

#[inline(always)]
fn pack(used: usize, limit: usize) -> usize {
    debug_assert!(limit <= MAX_LIMIT);
    debug_assert!(used <= limit);
    (used << HALF) | limit
}

/// 解出 `(已占用量, 容量)`。
#[inline(always)]
fn unpack(state: usize) -> (usize, usize) {
    (state >> HALF, state & MASK)
}

/// 创建或调整容量时可能出现的错误。
#[derive(Debug, PartialEq, Eq)]
pub enum ResizeError {
    /// 请求的容量超过 [`MAX_LIMIT`]。
    TooLarge,
    /// 当时已占用量为所含的 `usize`，无法缩到目标容量。
    InUse(usize),
}

/// 一个可在多线程间共享的配额池。
pub struct Pool {
    state: AtomicUsize,
}

impl Pool {
    /// 创建容量为 `limit` 的池，初始占用为零。容量允许为零。
    pub fn new(limit: usize) -> Result<Self, ResizeError>
    where
        Self: Sized,
    {
        if limit > MAX_LIMIT {
            return Err(ResizeError::TooLarge);
        }
        Ok(Self {
            state: AtomicUsize::new(pack(0, limit)),
        })
    }

    /// 借出 `units` 个单位。
    ///
    /// `units == 0` 返回 `None`。对正数，只在某个实际观察到的状态下
    /// 可用量不足时才返回 `None`；极大的请求量也会正常返回 `None`。
    pub fn acquire(&self, units: usize) -> Option<Permit<'_>> {
        if units == 0 {
            return None;
        }
        let mut cur = self.state.load(Ordering::Acquire);
        loop {
            let (used, limit) = unpack(cur);
            // 恒有 used <= limit，故减法不下溢；极大的 units 在这里被拒绝。
            if units > limit - used {
                return None;
            }
            let next = pack(used + units, limit);
            match self
                .state
                .compare_exchange_weak(cur, next, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(_) => return Some(Permit { pool: self, units }),
                Err(actual) => cur = actual,
            }
        }
    }

    /// 把容量调整为 `limit`（可以为零）。
    ///
    /// 仅当当前已占用量不超过新容量时成功；否则返回 `InUse(当时占用量)`，
    /// 且不改变任何状态。
    pub fn resize(&self, limit: usize) -> Result<(), ResizeError> {
        if limit > MAX_LIMIT {
            return Err(ResizeError::TooLarge);
        }
        let mut cur = self.state.load(Ordering::Acquire);
        loop {
            let (used, _) = unpack(cur);
            if used > limit {
                return Err(ResizeError::InUse(used));
            }
            let next = pack(used, limit);
            match self
                .state
                .compare_exchange_weak(cur, next, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(_) => return Ok(()),
                Err(actual) => cur = actual,
            }
        }
    }

    /// 同一瞬间的 `(容量, 已占用)`。
    pub fn snapshot(&self) -> (usize, usize) {
        let (used, limit) = unpack(self.state.load(Ordering::Acquire));
        (limit, used)
    }

    /// 原子地把 `give` 里的令牌换成按 `want` 顺序持有的新令牌。
    ///
    /// 仅当 `give` 的每枚令牌（含零单位）都来自本池、`want` 的每个数量都为正、
    /// 并且交回这些配额后有足够容量时才成功。成功时旧令牌失效；
    /// 失败时原样返还输入数组（顺序、来源、单位数都不变），且不改变任何池的占用。
    /// `N`、`M` 可以为零，因而同一接口也支持批量获取与批量释放。
    pub fn exchange<'a, const N: usize, const M: usize>(
        &'a self,
        give: [Permit<'a>; N],
        want: [usize; M],
    ) -> Result<[Permit<'a>; M], [Permit<'a>; N]> {
        // 1. 校验交回的令牌并计量总量（溢出即失败）。
        let mut give_total = 0usize;
        let mut rejected = false;
        for i in 0..N {
            let permit = &give[i];
            if !core::ptr::eq(self, permit.pool) {
                rejected = true;
                break;
            }
            match give_total.checked_add(permit.units) {
                Some(total) => give_total = total,
                None => {
                    rejected = true;
                    break;
                }
            }
        }
        if rejected {
            return Err(give);
        }

        // 令牌成功时被“消费”，失败时原样返还，故先包进 ManuallyDrop。
        let give = ManuallyDrop::new(give);

        // 2. 校验请求量并计量总量（溢出即失败）。
        let mut want_total = 0usize;
        for &units in want.iter() {
            if units == 0 {
                return Err(ManuallyDrop::into_inner(give));
            }
            match want_total.checked_add(units) {
                Some(total) => want_total = total,
                None => return Err(ManuallyDrop::into_inner(give)),
            }
        }

        // 3. 用单条 CAS 完成“归还 + 借出”，对并发是不可分割的一步。
        let mut cur = self.state.load(Ordering::Acquire);
        loop {
            let (used, limit) = unpack(cur);
            if give_total > used {
                return Err(ManuallyDrop::into_inner(give));
            }
            let after = used - give_total;
            if want_total > limit - after {
                return Err(ManuallyDrop::into_inner(give));
            }
            let next = pack(after + want_total, limit);
            match self
                .state
                .compare_exchange_weak(cur, next, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(_) => {
                    return Ok(core::array::from_fn(|i| Permit {
                        pool: self,
                        units: want[i],
                    }))
                }
                Err(actual) => cur = actual,
            }
        }
    }

    /// 归还 `units` 个单位（由令牌析构时调用，恰好一次）。
    #[inline]
    fn release(&self, units: usize) {
        if units != 0 {
            self.state.fetch_sub(units << HALF, Ordering::Release);
        }
    }
}

/// 从某个 [`Pool`] 借出的 RAII 令牌，析构时自动归还它仍持有的单位。
pub struct Permit<'a> {
    pool: &'a Pool,
    units: usize,
}

impl<'a> Permit<'a> {
    /// 本令牌当前持有的单位数。
    pub fn units(&self) -> usize {
        self.units
    }

    /// 拆出恰好 `units` 个单位，本令牌减去同样的数量。
    ///
    /// `units == 0` 或超过本令牌数量时返回 `None`，本令牌不变；
    /// 允许拆走全部，留下零单位的本令牌。不改变池的占用量。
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

    /// 把 `other` 的单位并入本令牌。
    ///
    /// 只合并来自同一个池实例的令牌。成功时 `other` 的数量转给本令牌；
    /// 失败时原样把 `other` 放在 `Err` 里返还，本令牌也不变。
    /// 不改变池的占用量。
    pub fn merge(&mut self, other: Permit<'a>) -> Result<(), Permit<'a>> {
        if !core::ptr::eq(self.pool, other.pool) {
            return Err(other);
        }
        let total = match self.units.checked_add(other.units) {
            Some(total) => total,
            // 同池令牌之和不可能超过 MAX_LIMIT，这里只是防御性处理。
            None => return Err(other),
        };
        self.units = total;
        core::mem::forget(other);
        Ok(())
    }
}

impl<'a> Drop for Permit<'a> {
    fn drop(&mut self) {
        self.pool.release(self.units);
    }
}

/// 仅供 [`with_permits!`] 使用的内部构件，不属于公共 API。
#[doc(hidden)]
pub mod __private {
    use super::{Permit, Pool};

    /// 借用结果，避免在宏里出现可能被遮蔽的 `Option`/`Some`/`None`。
    pub enum Acquired<'a> {
        Granted(Permit<'a>),
        Denied,
    }

    /// 控制流的中间结果，避免在宏里出现可能被遮蔽的名字。
    pub enum Out<T> {
        Done(T),
        Failed,
    }

    #[inline]
    pub fn acquire<'a>(pool: &'a Pool, units: usize) -> Acquired<'a> {
        match pool.acquire(units) {
            Some(permit) => Acquired::Granted(permit),
            None => Acquired::Denied,
        }
    }
}

/// 在调用者控制流中批量借用不同池的配额。
///
/// ```ignore
/// let got = with_permits! {
///     let a = (&pool1, 2);
///     let mut b = (&pool2, 3);
///     => { Some((a, b)) } else { None }
/// };
/// ```
///
/// * 逐条、从左到右求值，每条先求池再求单位，各求值一次；
/// * 前条绑定对后条表达式以及成功块可见（名字可带 `mut`）；
/// * 任一条 `acquire` 失败就停止求值，先前仍持有的令牌先退出作用域，
///   然后执行一次失败块；
/// * 全部成功则执行一次成功块，其中可以显式移走令牌；
/// * 宏表达式的值就是所执行那个块的值，类型任意（包括 `Option`）；
/// * `?`、`return`、`break`、`continue` 在四个位置都保持宏调用处的
///   正常控制流语义，提前退出会自动释放仍持有的令牌。
#[macro_export]
macro_rules! with_permits {
    // ---- 内部：展开一条 `let mut 名字 = (池, 单位);` ----
    (@chain let mut $name:ident = ($pool:expr, $units:expr); $($rest:tt)*) => {{
        let __pool = $pool;
        let __units = $units;
        match $crate::__private::acquire(&__pool, __units) {
            $crate::__private::Acquired::Granted(__permit) => {
                let mut $name = __permit;
                $crate::with_permits!(@chain $($rest)*)
            }
            $crate::__private::Acquired::Denied => $crate::__private::Out::Failed,
        }
    }};

    // ---- 内部：展开一条 `let 名字 = (池, 单位);` ----
    (@chain let $name:ident = ($pool:expr, $units:expr); $($rest:tt)*) => {{
        let __pool = $pool;
        let __units = $units;
        match $crate::__private::acquire(&__pool, __units) {
            $crate::__private::Acquired::Granted(__permit) => {
                let $name = __permit;
                $crate::with_permits!(@chain $($rest)*)
            }
            $crate::__private::Acquired::Denied => $crate::__private::Out::Failed,
        }
    }};

    // ---- 内部：所有绑定都成功 ----
    (@chain => $success:block else $_failure:block) => {
        $crate::__private::Out::Done($success)
    };

    // ---- 对外入口：把成功块与失败块接在链条的两端 ----
    ($($head:tt)* => $success:block else $failure:block) => {
        match $crate::with_permits!(@chain $($head)* => $success else $failure) {
            $crate::__private::Out::Done(__value) => __value,
            $crate::__private::Out::Failed => $failure,
        }
    };
}
```