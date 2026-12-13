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

pub trait Lt<Rhs: Nat>: Nat {
    type Output: Bool;
}

impl Lt<Z> for Z {
    type Output = False;
}

impl<R: Nat> Lt<S<R>> for Z {
    type Output = True;
}

impl<N: Nat> Lt<Z> for S<N> {
    type Output = False;
}

impl<N, R> Lt<S<R>> for S<N>
where
    N: Nat + Lt<R>,
    R: Nat,
{
    type Output = <N as Lt<R>>::Output;
}
