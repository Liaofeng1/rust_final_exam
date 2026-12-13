```rust
#![no_std]
#![no_implicit_prelude]

// Type-level Peano naturals: `Z` = 0, `S<N>` = N + 1.
// Everything is computed in the type system; no runtime items are provided.

pub struct Z;

pub struct S<N>(::core::marker::PhantomData<N>);

pub trait Nat {
    const VALUE: usize;
}

pub trait Add<Rhs: Nat>: Nat {
    type Output: Nat;
}

pub trait Double: Nat {
    type Output: Nat;
}

// Z = 0
impl Nat for Z {
    const VALUE: usize = 0;
}

// S<N> = 1 + N
impl<N: Nat> Nat for S<N> {
    const VALUE: usize = 1 + <N as Nat>::VALUE;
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
// The recursive step recurses on the predecessor `N`, hence the bound
// `N: Add<S<R>>`; it is discharged structurally down to the `Z + S<R>` case.
impl<N: Nat, R: Nat> Add<S<R>> for S<N>
where
    N: Add<S<R>>,
{
    type Output = S<<N as Add<S<R>>>::Output>;
}

// Double<N> = N + N
impl<N: Nat> Double for N
where
    N: Add<N>,
{
    type Output = <N as Add<N>>::Output;
}
```