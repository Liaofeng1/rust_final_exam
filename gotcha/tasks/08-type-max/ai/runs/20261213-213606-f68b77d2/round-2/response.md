```rust
//! 类型级 Peano 自然数及其最大值。
//!
//! 所有运算都在类型层完成：本 crate 除一个与类型等价的关联常量外，
//! 不提供任何运行时 API。

#![no_std]
#![no_implicit_prelude]
#![deny(warnings)]

// `PhantomData` 不属于语言 prelude，必须显式引入。
use core::marker::PhantomData;

/// Peano 零：类型层的 `0`。
pub struct Z;

/// Peano 后继：`S<N>` 表示 `N + 1`。
///
/// 唯一的字段只是为了提到参数 `N`；字段设为 `pub` 是为了让外部
/// 也能构造该类型的值，它不携带任何数据。
pub struct S<N>(pub PhantomData<N>);

/// 类型层自然数。
pub trait Nat {
    /// 与该类型等价的数值，仅供常量求值/测试观察。
    const VALUE: usize;
}

/// 两个自然数的类型层最大值。
///
/// 递归实例：`Z max R = R`、`S<N> max Z = S<N>`、
/// `S<N> max S<R> = S<N max R>`。
pub trait Max<Rhs: Nat>: Nat {
    /// `max(Self, Rhs)`，结果一定是自然数。
    type Output: Nat;
}

impl Nat for Z {
    const VALUE: usize = 0;
}

impl<N: Nat> Nat for S<N> {
    const VALUE: usize = N::VALUE + 1;
}

/// `max(0, R) = R`
impl<R: Nat> Max<R> for Z {
    type Output = R;
}

/// `max(S<N>, 0) = S<N>`
impl<N: Nat> Max<Z> for S<N> {
    type Output = S<N>;
}

/// `max(S<N>, S<R>) = S<max(N, R)>`
impl<N: Nat, R: Nat> Max<S<R>> for S<N>
where
    N: Max<R>,
{
    type Output = S<N::Output>;
}
```