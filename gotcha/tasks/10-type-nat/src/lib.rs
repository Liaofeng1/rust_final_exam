#![no_std]
#![no_implicit_prelude]
#![forbid(unsafe_code)]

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

pub trait Add<Rhs: Nat>: Nat {
    type Output: Nat;
}

impl<N: Nat> Add<Z> for N {
    type Output = N;
}

impl<R: Nat> Add<S<R>> for Z {
    type Output = S<R>;
}

impl<N, R> Add<S<R>> for S<N>
where
    N: Nat + Add<S<R>>,
    R: Nat,
{
    type Output = S<<N as Add<S<R>>>::Output>;
}

pub trait Double: Nat {
    type Output: Nat;
}

impl<N> Double for N
where
    N: Nat + Add<N>,
{
    type Output = <N as Add<N>>::Output;
}
