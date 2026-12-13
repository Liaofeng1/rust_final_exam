```rust
#![no_std]
#![no_implicit_prelude]

//! Type-level Peano naturals with addition and multiplication.
//!
//! Every computation happens at the type level: `Add` and `Mul` only produce
//! associated types (`Output`), the single associated constant `Nat::VALUE`
//! merely exposes the denotation of a type to the outside world.

/// Zero: the Peano number `0`.
pub struct Z;

/// Successor: the Peano number `N + 1`.
///
/// The field is only there to use the type parameter `N`.
#[allow(dead_code)]
pub struct S<N>(core::marker::PhantomData<N>);

/// A type-level natural number.
pub trait Nat {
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

impl Nat for Z {
    const VALUE: usize = 0;
}

impl<N: Nat> Nat for S<N> {
    const VALUE: usize = N::VALUE + 1;
}

/// `N + Z = N`
impl<N: Nat> Add<Z> for N {
    type Output = N;
}

/// `Z + S<R> = S<R>`
impl<R: Nat> Add<S<R>> for Z {
    type Output = S<R>;
}

/// `S<N> + S<R> = S<N + S<R>>`
impl<N: Nat, R: Nat> Add<S<R>> for S<N>
where
    N: Add<S<R>>,
{
    type Output = S<<N as Add<S<R>>>::Output>;
}

/// `N * Z = Z`
impl<N: Nat> Mul<Z> for N {
    type Output = Z;
}

/// `Z * S<R> = Z`
impl<R: Nat> Mul<S<R>> for Z {
    type Output = Z;
}

/// `S<N> * S<R> = (N * S<R>) + S<R>`
impl<N: Nat, R: Nat> Mul<S<R>> for S<N>
where
    N: Mul<S<R>>,
    <N as Mul<S<R>>>::Output: Add<S<R>>,
{
    type Output = <<N as Mul<S<R>>>::Output as Add<S<R>>>::Output;
}
```