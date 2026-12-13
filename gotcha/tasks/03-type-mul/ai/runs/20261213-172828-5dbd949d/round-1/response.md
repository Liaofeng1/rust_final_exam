```rust
#![no_std]
#![no_implicit_prelude]

/// Type-level zero.
pub struct Z;

/// Type-level successor: `S<N>` represents `N + 1`.
pub struct S<N>(pub core::marker::PhantomData<N>);

/// A natural number at the type level.
pub trait Nat {
    /// The runtime value of this type-level natural.
    const VALUE: usize;
}

/// Type-level addition: `Self + Rhs`.
pub trait Add<Rhs: Nat>: Nat {
    type Output: Nat;
}

/// Type-level multiplication: `Self * Rhs`.
pub trait Mul<Rhs: Nat>: Nat {
    type Output: Nat;
}

// ---------------------------------------------------------------- Nat

impl Nat for Z {
    const VALUE: usize = 0;
}

impl<N: Nat> Nat for S<N> {
    const VALUE: usize = N::VALUE + 1;
}

// ---------------------------------------------------------------- Add
//
//   N       + Z     = N
//   Z       + S<R>  = S<R>
//   S<N>    + S<R>  = S<N + S<R>>
//
// The three impls are pairwise disjoint: their `Rhs` (`Z` vs `S<_>`)
// and/or their `Self` (`Z` vs `S<_>`) never coincide.

impl<N: Nat> Add<Z> for N {
    type Output = N;
}

impl<R: Nat> Add<S<R>> for Z {
    type Output = S<R>;
}

impl<N: Nat, R: Nat> Add<S<R>> for S<N>
where
    N: Add<S<R>>,
{
    type Output = S<<N as Add<S<R>>>::Output>;
}

// ---------------------------------------------------------------- Mul
//
//   N       * Z     = Z
//   Z       * S<R>  = Z
//   S<N>    * S<R>  = (N * S<R>) + S<R>

impl<N: Nat> Mul<Z> for N {
    type Output = Z;
}

impl<R: Nat> Mul<S<R>> for Z {
    type Output = Z;
}

impl<N: Nat, R: Nat> Mul<S<R>> for S<N>
where
    N: Mul<S<R>>,
    <N as Mul<S<R>>>::Output: Add<S<R>>,
{
    type Output = <<N as Mul<S<R>>>::Output as Add<S<R>>>::Output;
}
```