use task::{LendingIterator, WindowsMut};

mod allocation {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;

    thread_local! {
        static COUNT: Cell<Option<(usize, usize)>> = const { Cell::new(None) };
    }

    struct Counter;
    #[global_allocator]
    static ALLOCATOR: Counter = Counter;

    fn record(bytes: usize) {
        let _ = COUNT.try_with(|count| {
            if let Some((n, total)) = count.get() {
                count.set(Some((n + 1, total + bytes)));
            }
        });
    }

    unsafe impl GlobalAlloc for Counter {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            record(layout.size());
            unsafe { System.alloc(layout) }
        }
        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            unsafe { System.dealloc(ptr, layout) }
        }
    }

    pub fn measured<T>(f: impl FnOnce() -> T) -> (T, (usize, usize)) {
        COUNT.set(Some((0, 0)));
        let result = f();
        (result, COUNT.replace(None).unwrap())
    }
}

#[test]
fn front_and_back_take_disjoint_windows() {
    let mut data = [0usize, 1, 2, 3, 4, 5];
    let mut it = WindowsMut::new(&mut data, 2);
    assert_eq!(it.len(), 3);
    assert!(!it.is_empty());
    {
        let first = it.next().unwrap();
        assert_eq!(first, [0, 1]);
        first[0] = 10;
    }
    {
        let last = it.next_back().unwrap();
        assert_eq!(last, [4, 5]);
        last[1] = 50;
    }
    {
        let middle = it.next().unwrap();
        assert_eq!(middle, [2, 3]);
    }
    assert_eq!(it.len(), 0);
    assert!(it.is_empty());
    assert!(it.next().is_none());
    assert!(it.next_back().is_none());
    assert_eq!(data, [10, 1, 2, 3, 4, 50]);
}

#[test]
fn remainder_is_not_yielded() {
    let mut data = [0usize, 1, 2, 3, 4];
    let mut it = WindowsMut::new(&mut data, 2);
    assert_eq!(it.len(), 2);
    {
        assert_eq!(it.next().unwrap(), [0, 1]);
    }
    {
        assert_eq!(it.next().unwrap(), [2, 3]);
    }
    assert!(it.next().is_none());
    data[4] = 40;
    assert_eq!(data, [0, 1, 2, 3, 40]);
}

#[test]
fn back_only_and_mixed_order() {
    let mut data = [0usize, 1, 2, 3, 4, 5, 6, 7];
    let mut it = WindowsMut::new(&mut data, 3);
    assert_eq!(it.len(), 2);
    {
        assert_eq!(it.next_back().unwrap(), [3, 4, 5]);
    }
    {
        assert_eq!(it.next().unwrap(), [0, 1, 2]);
    }
    assert_eq!(it.len(), 0);
    assert_eq!(data, [0, 1, 2, 3, 4, 5, 6, 7]);
}

#[test]
fn zero_width_and_short_inputs() {
    let mut data = [1, 2, 3];
    let mut it = WindowsMut::new(&mut data, 0);
    assert_eq!(it.len(), 0);
    assert!(it.next().is_none());
    assert!(it.next_back().is_none());

    let mut it = WindowsMut::new(&mut data, 4);
    assert_eq!(it.len(), 0);
    assert!(it.next().is_none());

    let mut empty: [u8; 0] = [];
    let it = WindowsMut::new(&mut empty, 1);
    assert_eq!(it.len(), 0);
    assert!(it.is_empty());
}

#[test]
fn zero_sized_type_and_no_clone_bound() {
    struct Z;
    let mut data = [const { Z }; 7];
    let mut it = WindowsMut::new(&mut data, 3);
    assert_eq!(it.len(), 2);
    {
        assert_eq!(it.next().unwrap().len(), 3);
    }
    {
        assert_eq!(it.next_back().unwrap().len(), 3);
    }
    assert!(it.next().is_none());
}

#[test]
fn works_through_the_trait() {    fn take_front<I: LendingIterator>(it: &mut I) -> Option<()> {
        let _ = it.next()?;
        Some(())
    }
    let mut data = [1, 2, 3, 4];
    let mut it = WindowsMut::new(&mut data, 2);
    assert_eq!(take_front(&mut it), Some(()));
    assert_eq!(it.len(), 1);
    assert_eq!(it.next().unwrap(), [3, 4]);
    assert!(it.next().is_none());
}

#[test]
fn counts_through_the_trait() {
    fn count<I: LendingIterator>(mut it: I) -> usize {
        let mut n = 0;
        while it.next().is_some() {
            n += 1;
        }
        n
    }
    let mut data = [0usize; 11];
    assert_eq!(count(WindowsMut::new(&mut data, 3)), 3);
    assert_eq!(count(WindowsMut::new(&mut data, 4)), 2);
}

#[test]
fn exact_multiple_and_width_one() {
    let mut data = [0usize, 1, 2, 3, 4, 5];
    let mut it = WindowsMut::new(&mut data, 6);
    assert_eq!(it.len(), 1);
    {
        assert_eq!(it.next_back().unwrap(), [0, 1, 2, 3, 4, 5]);
    }
    assert_eq!(it.len(), 0);

    let mut it = WindowsMut::new(&mut data, 1);
    assert_eq!(it.len(), 6);
    for i in 0..6 {
        assert_eq!(it.next().unwrap(), [i]);
    }
    assert!(it.next().is_none());
}

#[test]
fn construction_and_walking_do_not_allocate() {
    let mut data = [0u8; 4096];
    let (_, calls) = allocation::measured(|| {
        let mut it = WindowsMut::new(&mut data, 7);
        let mut count = 0;
        while let Some(window) = it.next() {
            count += window.len();
        }
        let mut it = WindowsMut::new(&mut data, 7);
        while let Some(window) = it.next_back() {
            count += window.len();
        }
        count
    });
    assert_eq!(calls.0, 0);
}

#[test]
fn split_at_splits_remaining_windows() {
    let mut data = [0usize, 1, 2, 3, 4, 5];
    let it = WindowsMut::new(&mut data, 2);
    let (mut left, mut right) = it.split_at(1);
    assert_eq!(left.len(), 1);
    assert_eq!(right.len(), 2);
    {
        let first = left.next().unwrap();
        assert_eq!(first, [0, 1]);
        first[0] = 10;
    }
    {
        let second = right.next().unwrap();
        assert_eq!(second, [2, 3]);
        second[1] = 30;
    }
    {
        assert_eq!(right.next_back().unwrap(), [4, 5]);
    }
    assert!(left.next().is_none());
    assert!(right.next().is_none());
    assert_eq!(data, [10, 1, 2, 30, 4, 5]);
}

#[test]
fn split_at_boundaries_and_after_consumption() {
    let mut data = [0usize, 1, 2, 3, 4, 5, 6, 7, 8, 9];
    let it = WindowsMut::new(&mut data, 2);
    let (left, right) = it.split_at(0);
    assert_eq!(left.len(), 0);
    assert_eq!(right.len(), 5);

    let it = WindowsMut::new(&mut data, 2);
    let (left, right) = it.split_at(5);
    assert_eq!(left.len(), 5);
    assert_eq!(right.len(), 0);

    let mut it = WindowsMut::new(&mut data, 2);
    {
        assert_eq!(it.next().unwrap(), [0, 1]);
    }
    let (mut left, mut right) = it.split_at(2);
    assert_eq!(left.len(), 2);
    assert_eq!(right.len(), 2);
    let mut left_lens = Vec::new();
    while let Some(w) = left.next() {
        left_lens.push(w.len());
    }
    let mut right_lens = Vec::new();
    while let Some(w) = right.next() {
        right_lens.push(w.len());
    }
    assert_eq!(left_lens, [2, 2]);
    assert_eq!(right_lens, [2, 2]);
}

#[test]
fn split_at_does_not_allocate() {
    let mut data = [0u8; 1024];
    let it = WindowsMut::new(&mut data, 7);
    let (res, calls) = allocation::measured(|| it.split_at(10));
    assert_eq!(calls.0, 0);
    let (left, right) = res;
    assert_eq!(left.len() + right.len(), 146);
}