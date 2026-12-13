```rust
#![no_std]
#![no_implicit_prelude]

/// 0
pub struct Z;

/// N + 1
pub struct S<N>(pub core::marker::PhantomData<N>);

/// Type-level natural number.
pub trait Nat {
    const VALUE: usize;
}

impl Nat for Z {
    const VALUE: usize = 0;
}

impl<N: Nat> Nat for S<N> {
    const VALUE: usize = 1 + <N as Nat>::VALUE;
}

/// Type-level addition.
pub trait Add<Rhs: Nat>: Nat {
    type Output: Nat;
}

// N + Z = N
impl<N: Nat> Add<Z> for N {
    type Output = N;
}

// Z + S<R> = S<R>
impl<R: Nat> Add<S<R>> for Z {
    type Output = S<R>;
}

// S<N> + S<R> = S<N + S<R>>
impl<N: Nat, R: Nat> Add<S<R>> for S<N>
where
    N: Add<S<R>>,
{
    type Output = S<<N as Add<S<R>>>::Output>;
}

/// Type-level doubling: N + N.
pub trait Double: Nat {
    type Output: Nat;
}

impl<N: Nat> Double for N
where
    N: Add<N>,
{
    type Output = <N as Add<N>>::Output;
}
```