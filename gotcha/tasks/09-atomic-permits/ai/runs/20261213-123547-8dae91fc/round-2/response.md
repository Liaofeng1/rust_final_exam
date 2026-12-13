```rust
//! 可并发调整的 RAII 配额池。
//!
//! # 实现要点
//!
//! [`Pool`] 的全部配额状态保存在**单个** `AtomicUsize` 中：
//!
//! ```text
//! state = (limit << SHIFT) | used      // 恒有 used <= limit <= MAX_LIMIT
//! ```
//!
//! 其中 `SHIFT = usize::BITS / 2`，容量与已占用量各占一半位宽。
//! 因此获取、释放、调整容量、快照以及 [`Pool::exchange`] 都只是这一个原子字上的
//! load / CAS 操作：天然可线性化，不使用互斥锁，也不做任何堆分配。

use std::sync::atomic::{AtomicUsize, Ordering};

/// 容量与已占用量各自的上限。
pub const MAX_LIMIT: usize = usize::MAX >> (usize::BITS / 2);

/// 状态字里低半位的位宽：容量与占用量各占一半。
const SHIFT: u32 = usize::BITS / 2;

/// 低半位掩码（数值上等于 [`MAX_LIMIT`]）。
const USED_MASK: usize = MAX_LIMIT;

/// 创建或调整容量失败的原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResizeError {
    /// 请求的容量超过 [`MAX_LIMIT`]。
    TooLarge,
    /// 当时的已占用量超过目标容量，字段保存当时的占用量。
    InUse(usize),
}

/// 配额池：可在线程间共享。
#[derive(Debug)]
pub struct Pool {
    /// `(limit << SHIFT) | used`
    state: AtomicUsize,
}

/// RAII 配额令牌：销毁时自动归还其仍持有的单位。
///
/// 令牌可以被拆分、合并，也可以跨线程移动。
#[derive(Debug)]
pub struct Permit<'a> {
    pool: &'a Pool,
    units: usize,
}

impl Pool {
    /// 创建配额池，初始占用量为零。容量超过 [`MAX_LIMIT`] 时返回 `TooLarge`。
    /// 容量允许为零。
    pub fn new(limit: usize) -> Result<Self, ResizeError> {
        if limit > MAX_LIMIT {
            return Err(ResizeError::TooLarge);
        }
        Ok(Pool {
            state: AtomicUsize::new(limit << SHIFT),
        })
    }

    /// 借用 `units` 单位配额。
    ///
    /// * `units == 0` 返回 `None`；
    /// * 对正数，只有在某个实际观察到的状态里可用量不足时才返回 `None`；
    ///   否则占用成功。极大的请求量（例如 `usize::MAX`）也只会安静地返回 `None`。
    pub fn acquire(&self, units: usize) -> Option<Permit<'_>> {
        if units == 0 {
            return None;
        }
        let mut state = self.state.load(Ordering::Acquire);
        loop {
            let limit = state >> SHIFT;
            let used = state & USED_MASK;
            // 不变式保证 used <= limit，减法不会下溢。
            if units > limit - used {
                return None;
            }
            // used + units <= limit <= MAX_LIMIT：不会进位到高位，也不会溢出。
            let next = state + units;
            match self
                .state
                .compare_exchange_weak(state, next, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(_) => return Some(Permit { pool: self, units }),
                Err(actual) => state = actual,
            }
        }
    }

    /// 把容量调整为 `limit`。
    ///
    /// 仅当当前已占用量不超过新容量时成功；否则返回 `InUse(当时占用量)`，
    /// 且不改变任何状态。容量超过 [`MAX_LIMIT`] 时返回 `TooLarge`。
    pub fn resize(&self, limit: usize) -> Result<(), ResizeError> {
        if limit > MAX_LIMIT {
            return Err(ResizeError::TooLarge);
        }
        let mut state = self.state.load(Ordering::Acquire);
        loop {
            let used = state & USED_MASK;
            if used > limit {
                return Err(ResizeError::InUse(used));
            }
            let next = (limit << SHIFT) | used;
            match self
                .state
                .compare_exchange_weak(state, next, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(_) => return Ok(()),
                Err(actual) => state = actual,
            }
        }
    }

    /// 同一瞬间的 `(容量, 已占用量)`。
    pub fn snapshot(&self) -> (usize, usize) {
        let state = self.state.load(Ordering::Acquire);
        (state >> SHIFT, state & USED_MASK)
    }

    /// 原子地把 `give` 这组令牌换成 `want` 这组。
    ///
    /// 仅当 `give` 的每枚令牌（包括零单位令牌）都来自本池、`want` 的每个数量都为正，
    /// 并且交回这些配额后仍有足够容量时才成功。
    ///
    /// * 成功：旧令牌失效（其配额已在同一个原子操作中归还），返回按 `want` 顺序
    ///   持有各自数量的新令牌。
    /// * 失败：原样归还输入数组（顺序、来源、单位数都不变），池的状态完全不变。
    ///
    /// 计量（求和）或结果超出 `usize` 可表示范围时也正常失败。
    /// 整个交换是配额状态字上的单个 CAS，对并发的 `acquire` / `resize` /
    /// `exchange` / `snapshot` 是一个可线性化的操作：其他线程既看不到逐步
    /// 获取/释放的中间状态，也抢不到刚归还的单位。
    /// `N`、`M` 可以为零，因此同一接口支持批量获取与批量释放。
    pub fn exchange<'a, const N: usize, const M: usize>(
        &'a self,
        give: [Permit<'a>; N],
        want: [usize; M],
    ) -> Result<[Permit<'a>; M], [Permit<'a>; N]> {
        // 1) 校验来源并计量。任何一项不合格都原样返回输入。
        let mut valid = true;
        let mut give_total: usize = 0;
        for i in 0..N {
            let permit = &give[i];
            if !std::ptr::eq(permit.pool, self) {
                valid = false;
                break;
            }
            match give_total.checked_add(permit.units) {
                Some(total) => give_total = total,
                None => {
                    valid = false;
                    break;
                }
            }
        }
        if !valid {
            return Err(give);
        }

        let mut want_total: usize = 0;
        for i in 0..M {
            let units = want[i];
            if units == 0 {
                valid = false;
                break;
            }
            match want_total.checked_add(units) {
                Some(total) => want_total = total,
                None => {
                    valid = false;
                    break;
                }
            }
        }
        if !valid {
            return Err(give);
        }

        // 2) 单个 CAS 同时完成「归还 give + 取得 want」。
        let mut state = self.state.load(Ordering::Acquire);
        loop {
            let limit = state >> SHIFT;
            let used = state & USED_MASK;
            let after_give = match used.checked_sub(give_total) {
                Some(value) => value,
                None => return Err(give),
            };
            let new_used = match after_give.checked_add(want_total) {
                Some(value) if value <= limit => value,
                _ => return Err(give),
            };
            let next = (limit << SHIFT) | new_used;
            match self
                .state
                .compare_exchange_weak(state, next, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(_) => break,
                Err(actual) => state = actual,
            }
        }

        // 3) 旧令牌失效：配额已在上一步的 CAS 中归还，清零后正常 drop，
        //    不会重复释放，也不会泄漏令牌。
        let mut give = give;
        for permit in give.iter_mut() {
            permit.units = 0;
        }
        drop(give);

        Ok(want.map(|units| Permit { pool: self, units }))
    }
}

impl<'a> Permit<'a> {
    /// 当前持有的单位数。
    pub fn units(&self) -> usize {
        self.units
    }

    /// 拆出恰好 `units` 单位的新令牌，原令牌减少同样的数量。
    ///
    /// `units == 0` 或超过令牌数量时返回 `None`，原令牌不变。
    /// 允许拆走全部，留下零单位的原令牌。拆分不改变池的占用量。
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

    /// 把另一枚令牌并入本令牌。
    ///
    /// 仅当两枚令牌来自同一个池实例时成功，成功时对方的数量转给本令牌。
    /// 失败时通过 `Err(other)` 原样返还另一枚令牌，本令牌也不变。
    /// 合并不改变池的占用量。
    pub fn merge(&mut self, mut other: Permit<'a>) -> Result<(), Permit<'a>> {
        if !std::ptr::eq(self.pool, other.pool) {
            return Err(other);
        }
        match self.units.checked_add(other.units) {
            Some(total) => {
                self.units = total;
                other.units = 0;
                Ok(())
            }
            // 不变式保证同一池的存活令牌之和不超过占用量，此处不可达，
            // 保守地按失败处理，绝不破坏状态。
            None => Err(other),
        }
    }
}

impl<'a> Drop for Permit<'a> {
    fn drop(&mut self) {
        if self.units > 0 {
            self.pool.state.fetch_sub(self.units, Ordering::AcqRel);
        }
    }
}

/// `with_permits!` 用到的辅助项。
///
/// 全部通过 `$crate::` 路径引用，因而不受调用处重命名 crate 或遮蔽
/// `Some` / `None` / `Result` 等名字的影响。
#[doc(hidden)]
pub mod __macro_support {
    /// 与 `Option` 等价的小枚举：路径固定，可安全用于宏展开的模式匹配。
    pub enum Maybe<T> {
        /// 有值。
        Just(T),
        /// 无值。
        Nothing,
    }

    /// 把 `Option` 转换成 [`Maybe`]。
    #[inline]
    pub fn to_maybe<T>(value: Option<T>) -> Maybe<T> {
        match value {
            Some(v) => Maybe::Just(v),
            None => Maybe::Nothing,
        }
    }

    /// 恒为 `false` 的函数调用（非常量表达式），
    /// 仅用于让 `with_permits!` 零条绑定时的失败分支保持语法可达。
    #[inline]
    pub fn never() -> bool {
        false
    }
}

/// 在调用者的控制流中批量借用若干配额池。
///
/// 语法：零条或多条 `let 名字 = (池表达式, 单位数表达式);`（名字可带 `mut`），
/// 后接 `=> { 成功块 } else { 失败块 }`。
///
/// * 逐条、从左到右求值：每条先求池再求单位，各求值一次；
///   前条绑定对后条表达式与成功块可见。
/// * 某一条 `acquire` 返回 `None` 时立即停止求值，
///   等先前仍持有的令牌全部退出作用域（即被释放）之后，才执行一次失败块。
/// * 全部成功时执行一次成功块，成功块可以显式移走令牌；
///   未被移走的令牌在表达式结束时自动释放。
/// * 宏表达式的值是所执行块的值，类型任意（包括 `Option`）。
/// * 池表达式、单位表达式、成功块、失败块中的 `?`、`return`、`break`、`continue`
///   保持宏调用处的正常控制流语义，相应退出会自动释放仍持有的令牌。
/// * 支持嵌套调用、外部 crate 重命名，以及调用处遮蔽 `Some`、`None`、`Result` 等名字。
///
/// ```ignore
/// let value = with_permits! {
///     let mut a = (&pool_a, 2);
///     let b = (&pool_b, 3);
///     => {
///         let spare = a.split(1);      // 拆分不改变占用量
///         (a.units() + b.units(), spare)
///     }
///     else {
///         (0, None)                    // 失败块执行时令牌都已释放
///     }
/// };
/// ```
#[macro_export]
macro_rules! with_permits {
    // 零条绑定：执行一次成功块；失败块只做类型检查，永不执行。
    ( => $success:block else $fail:block ) => {{
        if $crate::__macro_support::never() {
            $fail
        } else {
            $success
        }
    }};
    // 一条或多条绑定。
    (
        $(let $($name:ident)+ = ( $pool:expr, $units:expr ) ;)+
        => $success:block else $fail:block
    ) => {{
        '__with_permits_outer: {
            #[allow(unused_labels)]
            let __with_permits_done = '__with_permits_try: {
                $(
                    let $($name)+
                        = match $crate::__macro_support::to_maybe(($pool).acquire($units)) {
                            $crate::__macro_support::Maybe::Just(__with_permits_permit)
                                => __with_permits_permit,
                            // 某一条失败：停止求值并退出内层块，
                            // 已借令牌随即出作用域被释放，然后再执行失败块。
                            $crate::__macro_support::Maybe::Nothing
                                => break '__with_permits_try,
                        };
                )+
                // 全部成功：在令牌仍在作用域内执行一次成功块，
                // 其值经由外层标签块送出，剩余令牌在此之前释放。
                break '__with_permits_outer $success;
            };
            $fail
        }
    }};
}
```