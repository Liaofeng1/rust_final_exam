use task::{Bool, False, Lt, Nat, S, True, Z};

type One = S<Z>;
type Two = S<One>;
type Three = S<Two>;
type Four = S<Three>;

trait Same<T> {}
impl<T> Same<T> for T {}

fn assert_same<A, B>()
where
    A: Same<B>,
{
}

#[test]
fn zero_cases() {
    type ZeroLtZero = <Z as Lt<Z>>::Output;
    type ZeroLtOne = <Z as Lt<One>>::Output;
    type OneLtZero = <One as Lt<Z>>::Output;
    assert_same::<ZeroLtZero, False>();
    assert_same::<ZeroLtOne, True>();
    assert_same::<OneLtZero, False>();
    assert_eq!(<ZeroLtZero as Bool>::VALUE, false);
    assert_eq!(<ZeroLtOne as Bool>::VALUE, true);
}

#[test]
fn recursive_cases() {
    type TwoLtThree = <Two as Lt<Three>>::Output;
    type ThreeLtTwo = <Three as Lt<Two>>::Output;
    type ThreeLtThree = <Three as Lt<Three>>::Output;
    type FourLtTwo = <Four as Lt<Two>>::Output;
    assert_same::<TwoLtThree, True>();
    assert_same::<ThreeLtTwo, False>();
    assert_same::<ThreeLtThree, False>();
    assert_same::<FourLtTwo, False>();
    assert_eq!(<TwoLtThree as Bool>::VALUE, true);
}

#[test]
fn values_still_count() {
    assert_eq!(Z::VALUE, 0);
    assert_eq!(Four::VALUE, 4);
}
