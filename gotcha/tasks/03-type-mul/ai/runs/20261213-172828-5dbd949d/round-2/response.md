```rust
//! 类型级 Peano 算术：所有计算都在类型层完成，无运行时函数。
#![no_std]
#![no_implicit_prelude]

// 由于禁用了隐式 prelude，`PhantomData` 必须显式导入。
use ::core::marker::PhantomData;

/// 类型级 0。
pub struct Z;

/// 类型级后继：`S<N>` 表示 `N + 1`。
/// 字段使用 `PhantomData`，只为在类型层携带 `N`，不占运行时空间。
pub struct S<N>(pub PhantomData<N>);

/// 类型层自然数，附带运行时常量以便测试校验。
pub trait Nat {
    const VALUE: usize;
}

/// 类型层加法：`Self + Rhs`。
pub trait Add<Rhs: Nat>: Nat {
    type Output: Nat;
}

/// 类型层乘法：`Self * Rhs`。
pub trait Mul<Rhs: Nat>: Nat {
    type Output: Nat;
}

// ---------------------------------------------------------------- Nat

impl Nat for Z {
    const VALUE: usize = 0;
}

impl<N> Nat for S<N>
where
    N: Nat,
{
    const VALUE: usize = <N as Nat>::VALUE + 1;
}

// ---------------------------------------------------------------- Add
// N     + Z     = N
// Z     + S<R>  = S<R>
// S<N>  + S<R>  = S<N + S<R>>

impl<N> Add<Z> for N
where
    N: Nat,
{
    type Output = N;
}

impl<R> Add<S<R>> for Z
where
    R: Nat,
{
    type Output = S<R>;
}

impl<N, R> Add<S<R>> for S<N>
where
    N: Nat + Add<S<R>>,
    R: Nat,
    <N as Add<S<R>>>::Output: Nat,
{
    type Output = S<<N as Add<S<R>>>::Output>;
}

// ---------------------------------------------------------------- Mul
// N     * Z     = Z
// Z     * S<R>  = Z
// S<N>  * S<R>  = (N * S<R>) + S<R>

impl<N> Mul<Z> for N
where
    N: Nat,
{
    type Output = Z;
}

impl<R> Mul<S<R>> for Z
where
    R: Nat,
{
    type Output = Z;
}

impl<N, R> Mul<S<R>> for S<N>
where
    N: Nat + Mul<S<R>>,
    R: Nat,
    <N as Mul<S<R>>>::Output: Nat + Add<S<R>>,
    <<N as Mul<S<R>>>::Output as Add<S<R>>>::Output: Nat,
{
    type Output = <<N as Mul<S<R>>>::Output as Add<S<R>>>::Output;
}
```