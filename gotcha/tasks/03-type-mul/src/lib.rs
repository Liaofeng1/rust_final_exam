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

pub trait Mul<Rhs: Nat>: Nat {
    type Output: Nat;
}

impl<N: Nat> Mul<Z> for N {
    type Output = Z;
}

impl<R: Nat> Mul<S<R>> for Z {
    type Output = Z;
}

impl<N, R> Mul<S<R>> for S<N>
where
    N: Nat + Mul<S<R>> + Add<S<R>>,
    R: Nat,
    <N as Mul<S<R>>>::Output: Add<S<R>>,
{
    type Output = <<N as Mul<S<R>>>::Output as Add<S<R>>>::Output;
}
