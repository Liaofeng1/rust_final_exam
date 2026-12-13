```rust
//! Type-level Peano natural numbers and a type-level strict comparison.
//!
//! Every "computation" happens in the type system: the crate contains no
//! runtime functions, no `unsafe`, no `std`/`alloc` and no heap usage.

#![no_std]
#![no_implicit_prelude]
#![deny(warnings)]

use core::marker::PhantomData;

/// Type-level zero.
pub struct Z;

/// Type-level successor: `S<N>` represents `N + 1`.
// The field exists only to own the type parameter `N`; it is never read.
#[allow(dead_code)]
pub struct S<N>(PhantomData<N>);

/// Type-level truth value `true`.
pub struct True;

/// Type-level truth value `false`.
pub struct False;

/// A type-level boolean.
pub trait Bool {
    /// The runtime value of this type-level boolean.
    const VALUE: bool;
}

/// A type-level natural number.
pub trait Nat {
    /// The runtime value of this type-level natural number.
    const VALUE: usize;
}

/// Strict "less than" relation over type-level natural numbers.
pub trait Lt<Rhs: Nat>: Nat {
    /// `True` if `Self < Rhs`, `False` otherwise; always a `Bool`.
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
    const VALUE: usize = N::VALUE + 1;
}

// Z < Z == False
impl Lt<Z> for Z {
    type Output = False;
}

// Z < S<R> == True
impl<R: Nat> Lt<S<R>> for Z {
    type Output = True;
}

// S<N> < Z == False
impl<N: Nat> Lt<Z> for S<N> {
    type Output = False;
}

// S<N> < S<R> == N < R
impl<N: Nat, R: Nat> Lt<S<R>> for S<N>
where
    N: Lt<R>,
{
    type Output = <N as Lt<R>>::Output;
}
```