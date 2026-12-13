use task::{Bool, False, Nat, NatEq, S, True, Z};

type One = S<Z>;
type Two = S<One>;
type Three = S<Two>;

trait Same<T> {}
impl<T> Same<T> for T {}

fn assert_same<A, B>()
where
    A: Same<B>,
{
}

#[test]
fn zero_cases() {
    type ZeroEqZero = <Z as NatEq<Z>>::Output;
    type ZeroEqOne = <Z as NatEq<One>>::Output;
    type OneEqZero = <One as NatEq<Z>>::Output;
    assert_same::<ZeroEqZero, True>();
    assert_same::<ZeroEqOne, False>();
    assert_same::<OneEqZero, False>();
    assert_eq!(<ZeroEqZero as Bool>::VALUE, true);
    assert_eq!(<ZeroEqOne as Bool>::VALUE, false);
}

#[test]
fn recursive_cases() {
    type TwoEqTwo = <Two as NatEq<Two>>::Output;
    type TwoEqThree = <Two as NatEq<Three>>::Output;
    type ThreeEqTwo = <Three as NatEq<Two>>::Output;
    type ThreeEqThree = <Three as NatEq<Three>>::Output;
    assert_same::<TwoEqTwo, True>();
    assert_same::<TwoEqThree, False>();
    assert_same::<ThreeEqTwo, False>();
    assert_same::<ThreeEqThree, True>();
    assert_eq!(<ThreeEqThree as Bool>::VALUE, true);
}

#[test]
fn values_still_count() {
    assert_eq!(Z::VALUE, 0);
    assert_eq!(Three::VALUE, 3);
}
