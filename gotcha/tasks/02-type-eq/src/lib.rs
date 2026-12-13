#![no_std]
#![no_implicit_prelude]
#![forbid(unsafe_code)]
#![deny(warnings)]

use ::core::marker::PhantomData;

pub struct Z;
pub struct S<N>(PhantomData<N>);

pub struct True;
pub struct False;

pub trait Bool {
    const VALUE: bool;
}

impl Bool for True {
    const VALUE: bool = true;
}

impl Bool for False {
    const VALUE: bool = false;
}

pub trait Nat {
    const VALUE: usize;
}

impl Nat for Z {
    const VALUE: usize = 0;
}

impl<N: Nat> Nat for S<N> {
    const VALUE: usize = 1 + N::VALUE;
}

pub trait NatEq<Rhs: Nat>: Nat {
    type Output: Bool;
}

impl NatEq<Z> for Z {
    type Output = True;
}

impl<R: Nat> NatEq<S<R>> for Z {
    type Output = False;
}

impl<N: Nat> NatEq<Z> for S<N> {
    type Output = False;
}

impl<N, R> NatEq<S<R>> for S<N>
where
    N: Nat + NatEq<R>,
    R: Nat,
{
    type Output = <N as NatEq<R>>::Output;
}
