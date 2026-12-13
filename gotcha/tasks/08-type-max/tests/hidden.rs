use task::{Max, Nat, S, Z};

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
    type ZeroZero = <Z as Max<Z>>::Output;
    type ZeroTwo = <Z as Max<Two>>::Output;
    type TwoZero = <Two as Max<Z>>::Output;
    assert_same::<ZeroZero, Z>();
    assert_same::<ZeroTwo, Two>();
    assert_same::<TwoZero, Two>();
    assert_eq!(<ZeroTwo as Nat>::VALUE, 2);
}

#[test]
fn recursive_cases() {
    type ThreeTwo = <Three as Max<Two>>::Output;
    type TwoThree = <Two as Max<Three>>::Output;
    type ThreeThree = <Three as Max<Three>>::Output;
    type FourTwo = <Four as Max<Two>>::Output;
    assert_same::<ThreeTwo, Three>();
    assert_same::<TwoThree, Three>();
    assert_same::<ThreeThree, Three>();
    assert_same::<FourTwo, Four>();
    assert_eq!(<ThreeTwo as Nat>::VALUE, 3);
    assert_eq!(<FourTwo as Nat>::VALUE, 4);
}

#[test]
fn values_still_count() {
    assert_eq!(Z::VALUE, 0);
    assert_eq!(Four::VALUE, 4);
}
