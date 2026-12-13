```rust
#![no_std]
#![no_implicit_prelude]

/// Peano 零：`0`。
pub struct Z;

/// Peano 后继：`N + 1`。
///
/// 不持有值，仅在类型层使用，因此字段为 `PhantomData`。
/// 注意 `#![no_implicit_prelude]` 下必须使用绝对路径。
pub struct S<N>(core::marker::PhantomData<N>);

/// 自然数的类型级接口。
pub trait Nat {
    const VALUE: usize;
}

/// 类型级加法：`Self + Rhs`。
pub trait Add<Rhs: Nat>: Nat {
    type Output: Nat;
}

/// 类型级加倍：`Self + Self`。
pub trait Double: Nat {
    type Output: Nat;
}

// ---- Nat ----

impl Nat for Z {
    const VALUE: usize = 0;
}

impl<N: Nat> Nat for S<N> {
    const VALUE: usize = 1 + <N as Nat>::VALUE;
}

// ---- Add ----
//
// 三个 impl 两两不重叠：
//   * Rhs = Z          -> `N + Z = N`
//   * Self = Z,  Rhs = S<R> -> `Z + S<R> = S<R>`
//   * Self = S<N>, Rhs = S<R> -> `S<N> + S<R> = S<N + S<R>>`
// 第一、二个 impl 的 Rhs 不同（Z vs S<_>），
// 第二、三个 impl 的 Self 不同（Z vs S<_>）。

/// `N + Z = N`
impl<N: Nat> Add<Z> for N {
    type Output = N;
}

/// `Z + S<R> = S<R>`
impl<R: Nat> Add<S<R>> for Z {
    type Output = S<R>;
}

/// `S<N> + S<R> = S<N + S<R>>`
///
/// 递归以 trait bound 的形式写在 where 子句中，只依赖更小的 `N`，
/// 对具体类型求值必然终止，规范化后得到 `S<S<...<Z>...>>`。
impl<N: Nat, R: Nat> Add<S<R>> for S<N>
where
    N: Add<S<R>>,
{
    type Output = S<<N as Add<S<R>>>::Output>;
}

// ---- Double ----

/// `N + N`
impl<N: Nat> Double for N
where
    N: Add<N>,
{
    type Output = <N as Add<N>>::Output;
}
```