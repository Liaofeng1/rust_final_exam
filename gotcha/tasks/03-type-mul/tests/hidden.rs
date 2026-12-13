use task::{Add, Mul, Nat, S, Z};

type One = S<Z>;
type Two = S<One>;
type Three = S<Two>;
type Four = S<Three>;
type Five = S<Four>;
type Six = S<Five>;
type Seven = S<Six>;
type Eight = S<Seven>;
type Nine = S<Eight>;
type Ten = S<Nine>;

trait Same<T> {}
impl<T> Same<T> for T {}

fn assert_same<A, B>()
where
    A: Same<B>,
{
}

#[test]
fn multiplication_normalizes_to_expected_types() {
    type TwoTimesThree = <Two as Mul<Three>>::Output;
    type ThreeTimesThree = <Three as Mul<Three>>::Output;
    type FourTimesTwo = <Four as Mul<Two>>::Output;
    type FiveTimesOne = <Five as Mul<One>>::Output;
    type FiveTimesZero = <Five as Mul<Z>>::Output;
    type ZeroTimesFive = <Z as Mul<Five>>::Output;
    assert_same::<TwoTimesThree, Six>();
    assert_same::<ThreeTimesThree, Nine>();
    assert_same::<FourTimesTwo, Eight>();
    assert_same::<FiveTimesOne, Five>();
    assert_same::<FiveTimesZero, Z>();
    assert_same::<ZeroTimesFive, Z>();
    assert_eq!(<TwoTimesThree as Nat>::VALUE, 6);
    assert_eq!(<ThreeTimesThree as Nat>::VALUE, 9);
}

#[test]
fn values_and_addition_still_work() {
    assert_eq!(Ten::VALUE, 10);
    type Sum = <Four as Add<Five>>::Output;
    assert_same::<Sum, Nine>();
    assert_eq!(<Sum as Nat>::VALUE, 9);
}
