```rust
//! 类型级 Peano 自然数与类型级比较。
//!
//! 所有计算都在类型层完成：本 crate 不提供任何运行时函数，
//! 只有 `Bool` / `Nat` trait 上的关联常量可用于运行时观察结果。

#![no_std]
#![no_implicit_prelude]
#![deny(warnings)]
#![forbid(unsafe_code)]

/// Peano 零。
pub struct Z;

/// Peano 后继：`S<N>` 表示 `N + 1`。
///
/// 元组字段仅用于在类型层面提及 `N`，运行时从不读取。
pub struct S<N>(pub core::marker::PhantomData<N>);

/// 类型层的“真”。
pub struct True;

/// 类型层的“假”。
pub struct False;

/// 类型层布尔值。
pub trait Bool {
    /// 该类型层布尔值对应的运行时布尔值。
    const VALUE: bool;
}

/// 类型层自然数。
pub trait Nat {
    /// 该类型层自然数对应的运行时自然数。
    const VALUE: usize;
}

/// 类型层严格小于比较。
pub trait Lt<Rhs: Nat>: Nat {
    /// `Self < Rhs` 时为 `True`，否则为 `False`。
    type Output: Bool;
}

impl Bool for True {
    const VALUE: bool = true;
}

impl Bool for False {
    const VALUE: bool = false;
}

impl Nat for Z {
    const VALUE: usize = 0;
}

impl<N: Nat> Nat for S<N> {
    const VALUE: usize = <N as Nat>::VALUE + 1;
}

// Z < Z = False
impl Lt<Z> for Z {
    type Output = False;
}

// Z < S<R> = True
impl<R: Nat> Lt<S<R>> for Z {
    type Output = True;
}

// S<N> < Z = False
impl<N: Nat> Lt<Z> for S<N> {
    type Output = False;
}

// S<N> < S<R> = N < R
impl<N: Nat, R: Nat> Lt<S<R>> for S<N>
where
    N: Lt<R>,
{
    type Output = <N as Lt<R>>::Output;
}
```