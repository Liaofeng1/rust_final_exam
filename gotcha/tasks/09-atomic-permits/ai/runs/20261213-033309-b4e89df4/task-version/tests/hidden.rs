use std::sync::Barrier;
use std::thread;
use task::{Pool, ResizeError, MAX_LIMIT};

#[test]
fn handles_maximum_fields_and_invalid_arguments_without_wrapping() {
    assert!(matches!(
        Pool::new(MAX_LIMIT + 1),
        Err(ResizeError::TooLarge)
    ));
    let pool = Pool::new(MAX_LIMIT).unwrap();
    assert!(pool.acquire(0).is_none());
    assert!(pool.acquire(usize::MAX).is_none());
    let all = pool.acquire(MAX_LIMIT).unwrap();
    assert_eq!(pool.snapshot(), (MAX_LIMIT, MAX_LIMIT));
    assert!(pool.acquire(1).is_none());
    assert_eq!(pool.resize(MAX_LIMIT + 1), Err(ResizeError::TooLarge));
    assert_eq!(pool.resize(0), Err(ResizeError::InUse(MAX_LIMIT)));
    drop(all);
    assert_eq!(pool.resize(0), Ok(()));
    assert_eq!(pool.snapshot(), (0, 0));
}

#[test]
fn splitting_and_merging_transfer_ownership_without_releasing_budget() {
    let pool = Pool::new(9).unwrap();
    let mut a = pool.acquire(5).unwrap();
    let b = pool.acquire(4).unwrap();
    assert!(a.split(0).is_none());
    assert!(a.split(6).is_none());
    let part = a.split(5).unwrap();
    assert_eq!(a.units(), 0);
    assert_eq!(part.units(), 5);
    assert_eq!(pool.snapshot(), (9, 9));
    assert!(a.merge(b).is_ok());
    assert!(a.merge(part).is_ok());
    assert_eq!(a.units(), 9);
    assert_eq!(pool.snapshot(), (9, 9));
    drop(a);
    assert_eq!(pool.snapshot(), (9, 0));
}

#[test]
fn equal_capacity_is_not_equal_pool_identity() {
    let left = Pool::new(5).unwrap();
    let right = Pool::new(5).unwrap();
    let mut a = left.acquire(2).unwrap();
    let b = right.acquire(3).unwrap();
    let returned = a.merge(b).expect_err("different pool");
    assert_eq!((a.units(), returned.units()), (2, 3));
    assert_eq!(left.snapshot(), (5, 2));
    assert_eq!(right.snapshot(), (5, 3));
    drop(returned);
    assert_eq!(right.snapshot(), (5, 0));
}

#[test]
fn acquire_and_shrink_cannot_both_win_from_the_same_empty_pool() {
    let pool = Pool::new(1).unwrap();
    for _ in 0..32 {
        pool.resize(1).unwrap();
        let start = Barrier::new(2);

        thread::scope(|scope| {
            let acquired = scope.spawn(|| {
                start.wait();
                pool.acquire(1)
            });
            start.wait();
            let resize = pool.resize(0);

            let permit = acquired.join().unwrap();
            match resize {
                Ok(()) => {
                    assert!(permit.is_none());
                    assert_eq!(pool.snapshot(), (0, 0));
                }
                Err(ResizeError::InUse(1)) => {
                    assert_eq!(permit.as_ref().unwrap().units(), 1);
                    assert_eq!(pool.snapshot(), (1, 1));
                }
                error => panic!("unexpected resize result: {error:?}"),
            }
        });
    }
}

#[test]
fn a_partial_split_can_leave_its_thread_before_the_rest_is_released() {
    let pool = Pool::new(6).unwrap();
    let mut owner = pool.acquire(6).unwrap();
    let part = owner.split(2).unwrap();
    assert_eq!((owner.units(), part.units()), (4, 2));
    thread::scope(|s| s.spawn(move || drop(part)).join().unwrap());
    assert_eq!(pool.snapshot(), (6, 4));
    pool.resize(4).unwrap();
    pool.resize(7).unwrap();
    let extra = pool.acquire(3).unwrap();
    assert_eq!(pool.snapshot(), (7, 7));
    drop(owner);
    assert_eq!(pool.snapshot(), (7, 3));
    drop(extra);
    assert_eq!(pool.snapshot(), (7, 0));
}

#[test]
fn exchanges_handle_mixed_pools_overflow_and_empty_arrays() {
    let a = Pool::new(8).unwrap();
    let b = Pool::new(8).unwrap();
    let mut original = a.acquire(3).unwrap();
    let three = original.split(3).unwrap();
    let foreign = b.acquire(1).unwrap();
    let [foreign, zero] = match a.exchange([foreign, original], [1]) {
        Err(v) => v,
        Ok(_) => panic!("foreign pool"),
    };
    assert_eq!((foreign.units(), zero.units()), (1, 0));
    let [foreign] = match a.exchange([foreign], []) {
        Err(v) => v,
        Ok(_) => panic!("foreign pool"),
    };
    drop(foreign);
    assert_eq!(b.snapshot(), (8, 0));
    let [three, zero] = match a.exchange([three, zero], [usize::MAX, 2]) {
        Err(v) => v,
        Ok(_) => panic!("overflow"),
    };
    let [three, zero] = match a.exchange([three, zero], [0]) {
        Err(v) => v,
        Ok(_) => panic!("zero request"),
    };
    let [x, y, z] = a.exchange([zero, three], [2, 1, 5]).ok().unwrap();
    assert_eq!((x.units(), y.units(), z.units()), (2, 1, 5));
    assert_eq!(a.snapshot(), (8, 8));
    a.exchange([x, y, z], []).ok().unwrap();
    assert_eq!(a.snapshot(), (8, 0));
    let [single] = a.exchange([], [4]).ok().unwrap();
    assert_eq!(single.units(), 4);
    a.exchange([], []).ok().unwrap();
    assert_eq!(a.snapshot(), (8, 4));
}

#[test]
fn exchanging_a_full_budget_never_temporarily_frees_units() {
    let pool = Pool::new(8).unwrap();
    let mut pair = pool.exchange([], [3, 5]).ok().unwrap();
    let ready = Barrier::new(2);
    let pair = thread::scope(|s| {
        let other = s.spawn(|| {
            ready.wait();
            for _ in 0..10000 {
                assert_eq!(pool.snapshot(), (8, 8));
                assert!(pool.acquire(1).is_none());
            }
        });
        ready.wait();
        for i in 0..10000 {
            pair = pool
                .exchange(pair, if i % 2 == 0 { [4, 4] } else { [3, 5] })
                .ok()
                .unwrap();
        }
        other.join().unwrap();
        pair
    });
    assert_eq!(pool.snapshot(), (8, 8));
    drop(pair);
    assert_eq!(pool.snapshot(), (8, 0));
}
