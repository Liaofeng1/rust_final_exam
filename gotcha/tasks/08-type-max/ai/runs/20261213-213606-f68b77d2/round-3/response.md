```rust
#![no_std]
#![no_implicit_prelude]
#![deny(warnings)]
#![recursion_limit = "256"]

// 类型级 Peano 自然数：`Z` = 0，`S<N>` = N + 1。
// 不提供任何运行时函数，所有计算都在类型层完成。

/// 0
pub struct Z;

/// N + 1。字段必须为 `pub`，否则 `#![deny(warnings)]` 会因
/// "field is never read" 而报错；公开字段对类型层使用完全无影响。
pub struct S<N>(pub ::core::marker::PhantomData<N>);

/// 类型级自然数的数值（供测试读取）。
pub trait Nat {
    const VALUE: usize;
}

/// 类型级取最大值：`Self max Rhs`。
pub trait Max<Rhs: Nat>: Nat {
    type Output: Nat;
}

impl Nat for Z {
    const VALUE: usize = 0;
}

impl<N: Nat> Nat for S<N> {
    const VALUE: usize = <N as Nat>::VALUE + 1;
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
impl<N: Nat, R: Nat> Max<S<R>> for S<N>
where
    N: Max<R>,
{
    type Output = S<<N as Max<R>>::Output>;
}
```