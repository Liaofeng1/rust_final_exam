use task::{Add, Double, Nat, S, Z};

type One = S<Z>;
type Two = S<One>;
type Three = S<Two>;
type Four = S<Three>;
type Five = S<Four>;
type Six = S<Five>;
type Ten = S<S<S<S<S<Five>>>>>;

trait Same<T> {}
impl<T> Same<T> for T {}

fn assert_same<A, B>()
where
    A: Same<B>,
{
}

#[test]
fn peano_values() {
    assert_eq!(Z::VALUE, 0);
    assert_eq!(One::VALUE, 1);
    assert_eq!(Four::VALUE, 4);
    assert_eq!(Ten::VALUE, 10);
}

#[test]
fn add_normalizes_to_the_expected_type() {
    type ZeroPlusZero = <Z as Add<Z>>::Output;
    type ZeroPlusTwo = <Z as Add<Two>>::Output;
    type TwoPlusZero = <Two as Add<Z>>::Output;
    type TwoPlusThree = <Two as Add<Three>>::Output;
    type FivePlusFive = <Five as Add<Five>>::Output;
    assert_same::<ZeroPlusZero, Z>();
    assert_same::<ZeroPlusTwo, Two>();
    assert_same::<TwoPlusZero, Two>();
    assert_same::<TwoPlusThree, Five>();
    assert_same::<FivePlusFive, Ten>();
    assert_eq!(<TwoPlusThree as Nat>::VALUE, 5);
}

#[test]
fn double_uses_add_recursively() {
    type DoubleZero = <Z as Double>::Output;
    type DoubleOne = <One as Double>::Output;
    type DoubleThree = <Three as Double>::Output;
    assert_same::<DoubleZero, Z>();
    assert_same::<DoubleOne, Two>();
    assert_same::<DoubleThree, Six>();
    assert_eq!(<DoubleThree as Nat>::VALUE, 6);
}
