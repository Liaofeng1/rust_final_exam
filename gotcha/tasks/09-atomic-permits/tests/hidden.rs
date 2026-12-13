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

#[test]
fn acquisition_macro_rolls_back_before_fallback_and_preserves_nested_optional_values() {
    use task::with_permits;
    let a = Pool::new(2).unwrap();
    let b = Pool::new(1).unwrap();
    let mut eval = Vec::new();
    let x = with_permits! {
        let p=({eval.push(1);&a},{eval.push(2);2});
        let _q=({eval.push(3);&b},{eval.push(4);p.units()});
        let _r=({eval.push(5);&a},1);
        => {Some(11)} else {assert_eq!(a.snapshot(),(2,0));None}
    };
    assert_eq!(x, None);
    assert_eq!(eval, [1, 2, 3, 4]);
    let (first, second) = with_permits! {
       let mut p=(&a,2); =>{ let q=p.split(1).unwrap();(p,q) } else {panic!("unexpected")}
    };
    drop((first, second));
    let v: Option<usize> = with_permits! {=>{None}else{panic!("unreachable")}};
    assert_eq!(v, None);
}
#[test]
fn acquisition_macro_preserves_enclosing_return_question_mark_and_unlabeled_loop_control() {
    use task::with_permits;
    fn fallible(p: &Pool) -> Result<i32, u8> {
        with_permits! {let _a=(p,1);let _b=(p,Err::<usize,u8>(7)?);=>{Ok(2)}else{Ok(-1)}}
    }
    let pool = Pool::new(2).unwrap();
    assert_eq!(fallible(&pool), Err(7));
    assert_eq!(pool.snapshot(), (2, 0));
    let mut calls = 0;
    let answer = loop {
        calls += 1;
        let _: () = with_permits! {let _x=(&pool,1);let _y=(&pool,if calls==1 {continue}else{1});
        =>{if calls==2 {break 19}}else{panic!("acquire should succeed")}};
    };
    assert_eq!((calls, answer, pool.snapshot()), (2, 19, (2, 0)));
}
#[test]
fn macro_expansion_is_hygienic_under_shadowing_and_nesting() {
    use task as renamed;
    #[allow(dead_code)]
    struct Some;
    #[allow(dead_code)]
    struct None;
    let pool = renamed::Pool::new(3).unwrap();
    let result = renamed::with_permits! { let value=(&pool,1); => {
        renamed::with_permits!{let inner=(&pool,value.units()); =>{17+inner.units()}else{0}}
    } else {0}};
    assert_eq!(result, 18);
}
