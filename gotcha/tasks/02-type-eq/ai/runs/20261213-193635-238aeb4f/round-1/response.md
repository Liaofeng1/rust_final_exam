```rust
#![no_std]
#![no_implicit_prelude]
#![deny(warnings)]

/// Peano natural number zero.
pub struct Z;

/// Peano successor: `S<N>` denotes the number `N + 1`.
pub struct S<N>(pub core::marker::PhantomData<N>);

/// Type-level truth value.
pub struct True;

/// Type-level falsity value.
pub struct False;

/// Type-level booleans.
pub trait Bool {
    /// The `bool` value corresponding to this type-level boolean.
    const VALUE: bool;
}

/// Type-level Peano natural numbers.
pub trait Nat {
    /// The `usize` value corresponding to this type-level natural number.
    const VALUE: usize;
}

/// Type-level equality test between Peano natural numbers.
pub trait NatEq<Rhs: Nat>: Nat {
    /// `True` if `Self` equals `Rhs`, `False` otherwise.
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

impl<N> Nat for S<N>
where
    N: Nat,
{
    const VALUE: usize = <N as Nat>::VALUE + 1;
}

// Z == Z = True
impl NatEq<Z> for Z {
    type Output = True;
}

// Z == S<R> = False
impl<R> NatEq<S<R>> for Z
where
    R: Nat,
{
    type Output = False;
}

// S<N> == Z = False
impl<N> NatEq<Z> for S<N>
where
    N: Nat,
{
    type Output = False;
}

// S<N> == S<R> = (N == R)
impl<N, R> NatEq<S<R>> for S<N>
where
    N: Nat + NatEq<R>,
    R: Nat,
{
    type Output = <N as NatEq<R>>::Output;
}
```