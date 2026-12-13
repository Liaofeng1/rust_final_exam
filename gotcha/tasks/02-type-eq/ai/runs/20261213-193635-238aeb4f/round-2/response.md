```rust
#![no_std]
#![no_implicit_prelude]
#![deny(warnings)]

//! 类型级 Peano 自然数与相等判定。
//!
//! 所有计算均在类型层完成：本 crate 不提供任何运行时函数、
//! 不使用 `std` / `alloc` / `unsafe`，只依赖 `core`。

/// Peano 零。
pub struct Z;

/// Peano 后继：`S<N>` 表示 `N + 1`。
///
/// 元组字段仅用于占位，使类型参数 `N` 真正被使用（零大小）。
/// `PhantomData` 使用绝对路径，不依赖 prelude。
pub struct S<N>(pub core::marker::PhantomData<N>);

/// 类型级布尔真。
pub struct True;

/// 类型级布尔假。
pub struct False;

/// 类型级布尔值。
pub trait Bool {
    const VALUE: bool;
}

/// 类型级自然数。
pub trait Nat {
    const VALUE: usize;
}

/// 类型级自然数相等判定：`Self == Rhs`，结果为类型级布尔值。
pub trait NatEq<Rhs: Nat>: Nat {
    type Output: Bool;
}

impl Nat for Z {
    const VALUE: usize = 0;
}

impl<N: Nat> Nat for S<N> {
    const VALUE: usize = N::VALUE + 1;
}

impl Bool for True {
    const VALUE: bool = true;
}

impl Bool for False {
    const VALUE: bool = false;
}

// Z == Z = True
impl NatEq<Z> for Z {
    type Output = True;
}

// Z == S<R> = False
impl<R: Nat> NatEq<S<R>> for Z {
    type Output = False;
}

// S<N> == Z = False
impl<N: Nat> NatEq<Z> for S<N> {
    type Output = False;
}

// S<N> == S<R> = (N == R)
impl<N: Nat, R: Nat> NatEq<S<R>> for S<N>
where
    N: NatEq<R>,
{
    type Output = <N as NatEq<R>>::Output;
}
```