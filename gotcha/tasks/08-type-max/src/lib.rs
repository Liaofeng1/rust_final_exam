#![no_std]
#![no_implicit_prelude]
#![forbid(unsafe_code)]
#![deny(warnings)]

use ::core::marker::PhantomData;

pub struct Z;
pub struct S<N>(PhantomData<N>);

pub trait Nat {
    const VALUE: usize;
}

impl Nat for Z {
    const VALUE: usize = 0;
}

impl<N: Nat> Nat for S<N> {
    const VALUE: usize = 1 + N::VALUE;
}

pub trait Max<Rhs: Nat>: Nat {
    type Output: Nat;
}

impl<R: Nat> Max<R> for Z {
    type Output = R;
}

impl<N: Nat> Max<Z> for S<N> {
    type Output = S<N>;
}

impl<N, R> Max<S<R>> for S<N>
where
    N: Nat + Max<R>,
    R: Nat,
{
    type Output = S<<N as Max<R>>::Output>;
}
