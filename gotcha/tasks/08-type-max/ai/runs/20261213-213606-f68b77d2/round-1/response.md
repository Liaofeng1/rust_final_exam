```rust
#![no_std]
#![no_implicit_prelude]
#![deny(warnings)]

// `PhantomData` 显式引入，因为 prelude 被禁用。
use core::marker::PhantomData;

/// Peano 零。
pub struct Z;

/// Peano 后继：`S<N>` 表示 `N + 1`。
///
/// 字段仅用于占用类型参数，故使用 `PhantomData`。
pub struct S<N>(pub PhantomData<N>);

/// 自然数类型：`VALUE` 是对应的运行时数值（仅用于测试/调试）。
pub trait Nat {
    const VALUE: usize;
}

/// 类型级最大值：`Self max Rhs`。
pub trait Max<Rhs: Nat>: Nat {
    type Output: Nat;
}

impl Nat for Z {
    const VALUE: usize = 0;
}

impl<N: Nat> Nat for S<N> {
    const VALUE: usize = N::VALUE + 1;
}

// Z max R = R
impl<R: Nat> Max<R> for Z {
    type Output = R;
}

// S<N> max Z = S<N>
impl<N: Nat> Max<Z> for S<N> {
    type Output = S<N>;
}

// S<N> max S<R> = S<N max R>
//
// 与上面的 `Max<Z> for S<N>` 不重叠（Rhs 分别为 `S<R>` 与 `Z`），
// 与 `Max<R> for Z` 不重叠（Self 分别为 `S<N>` 与 `Z`）。
impl<N: Nat, R: Nat> Max<S<R>> for S<N>
where
    N: Max<R>,
{
    type Output = S<<N as Max<R>>::Output>;
}
```