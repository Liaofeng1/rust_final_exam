```rust
//! Type-level Peano natural numbers and decidable equality between them.
//!
//! The crate exposes no runtime API: every "computation" is performed by the
//! trait solver while normalising associated types and constants.

#![no_std]
#![no_implicit_prelude]
#![deny(warnings)]
#![forbid(unsafe_code)]

/// The Peano natural number `0`.
pub struct Z;

/// The Peano successor: `S<N>` is `N + 1`.
pub struct S<N>(pub core::marker::PhantomData<N>);

/// The type-level boolean `true`.
pub struct True;

/// The type-level boolean `false`.
pub struct False;

/// Type-level booleans.
pub trait Bool {
    const VALUE: bool;
}

/// Type-level natural numbers.
pub trait Nat {
    const VALUE: usize;
}

/// Type-level equality between natural numbers.
pub trait NatEq<Rhs: Nat>: Nat {
    type Output: Bool;
}

impl Bool for True {
    const VALUE: bool = true;
}

impl Bool for False {
    const VALUE: bool = false;
}

impl Nat for Z {
    const VALUE: usize = 0;
}

impl<N: Nat> Nat for S<N> {
    const VALUE: usize = <N as Nat>::VALUE + 1;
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
    <N as NatEq<R>>::Output: Bool,
{
    type Output = <N as NatEq<R>>::Output;
}
```