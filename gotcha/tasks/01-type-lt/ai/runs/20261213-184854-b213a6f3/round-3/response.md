```rust
//! 类型级 Peano 自然数与比较。
//!
//! 本 crate 不提供任何运行时函数：所有运算都在类型层完成，
//! 仅有的常量（`Bool::VALUE`、`Nat::VALUE`）用于测试读取结果。

#![no_std]
#![no_implicit_prelude]
#![deny(warnings)]
#![recursion_limit = "4096"]

// 隐式 prelude 已被关闭：所有外部名字都必须显式 `use` 或使用绝对路径。
// `core` 由 `#![no_std]` 自动注入。
use ::core::marker::PhantomData;

/// Peano 零。
pub struct Z;

/// Peano 后继：`S<N>` 即 `N + 1`。
///
/// 字段设为 `pub` 以便只在类型层使用时不会触发未使用字段的告警，
/// 同时保留零大小、无堆分配的性质。
pub struct S<N>(pub PhantomData<N>);

/// 类型层的 `true`。
pub struct True;

/// 类型层的 `false`。
pub struct False;

/// 类型层布尔值。
pub trait Bool {
    /// 对应的运行时布尔值。
    const VALUE: bool;
}

impl Bool for True {
    const VALUE: bool = true;
}

impl Bool for False {
    const VALUE: bool = false;
}

/// 类型层自然数。
pub trait Nat {
    /// 对应的运行时数值。
    const VALUE: usize;
}

impl Nat for Z {
    const VALUE: usize = 0;
}

impl<N: Nat> Nat for S<N> {
    const VALUE: usize = <N as Nat>::VALUE + 1;
}

/// 类型层严格小于：`Self < Rhs`，结果放在关联类型 `Output` 中。
pub trait Lt<Rhs: Nat>: Nat {
    /// `True` 表示 `Self < Rhs`，否则为 `False`。
    type Output: Bool;
}

// 0 < 0 = false
impl Lt<Z> for Z {
    type Output = False;
}

// 0 < R + 1 = true
impl<Rhs: Nat> Lt<S<Rhs>> for Z {
    type Output = True;
}

// N + 1 < 0 = false
impl<N: Nat> Lt<Z> for S<N> {
    type Output = False;
}

// N + 1 < R + 1 = N < R
//
// `Lt` 自身声明了 `type Output: Bool`，因此投影
// `<N as Lt<Rhs>>::Output` 自动满足 `Bool` 约束，递归可正常通过编译。
impl<N: Nat, Rhs: Nat> Lt<S<Rhs>> for S<N>
where
    N: Lt<Rhs>,
{
    type Output = <N as Lt<Rhs>>::Output;
}
```