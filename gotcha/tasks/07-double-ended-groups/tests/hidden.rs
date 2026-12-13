use std::iter::FusedIterator;
use task::merge_groups;

#[test]
fn groups_from_both_ends_without_repeating_or_splitting_keys() {
    let left = [1, 1, 3, 5, 5, 9];
    let right = [1, 2, 2, 5, 8, 8, 9];
    let mut groups = merge_groups(&left, &right, Ord::cmp);
    assert_eq!(groups.size_hint(), (1, Some(13)));
    let last = groups.next_back().unwrap();
    assert_eq!((last.left, last.right), (&[9][..], &[9][..]));
    assert_eq!(last.left.as_ptr(), left[5..].as_ptr());
    let first = groups.next().unwrap();
    assert_eq!((first.left, first.right), (&[1, 1][..], &[1][..]));
    assert_eq!(groups.size_hint(), (1, Some(8)));
    assert_eq!(groups.next_back().unwrap().right, &[8, 8]);
    assert_eq!(groups.next().unwrap().right, &[2, 2]);
    assert_eq!(groups.next().unwrap().left, &[3]);
    let middle = groups.next_back().unwrap();
    assert_eq!((middle.left, middle.right), (&[5, 5][..], &[5][..]));
    assert_eq!(middle.left.as_ptr(), left[3..].as_ptr());
    assert_eq!(groups.size_hint(), (0, Some(0)));
    assert!(groups.next().is_none());
    assert!(groups.next_back().is_none());
}

#[test]
fn comparator_defines_key_equality_and_groups_preserve_payloads() {
    struct Row(u8, String);
    let left = [Row(2, "a".into()), Row(2, "b".into()), Row(1, "c".into())];
    let right = [Row(2, "x".into()), Row(1, "y".into()), Row(1, "z".into())];
    let mut calls = 0;
    let mut groups = merge_groups(&left, &right, |a, b| {
        calls += 1;
        b.0.cmp(&a.0)
    });
    let tail = groups.next_back().unwrap();
    assert_eq!(tail.left[0].1, "c");
    assert_eq!(
        tail.right
            .iter()
            .map(|row| row.1.as_str())
            .collect::<Vec<_>>(),
        ["y", "z"]
    );
    let front = groups.next().unwrap();
    assert_eq!(
        front
            .left
            .iter()
            .map(|row| row.1.as_str())
            .collect::<Vec<_>>(),
        ["a", "b"]
    );
    assert_eq!(front.right[0].1, "x");
    assert!(groups.next().is_none());
    assert!(calls > 0);
}

#[test]
fn one_input_may_be_empty_and_result_is_fused() {
    fn fused(_: &impl FusedIterator) {}
    let right = [3, 7, 7];
    let mut groups = merge_groups(&[], &right, Ord::cmp);
    fused(&groups);
    let tail = groups.next_back().unwrap();
    assert!(tail.left.is_empty());
    assert_eq!(tail.right, [7, 7]);
    assert_eq!(groups.next().unwrap().right, [3]);
    assert!(groups.next_back().is_none());
    assert!(groups.next().is_none());
}

#[test]
fn a_large_equal_group_is_returned_whole() {
    let left = vec![0; 6000];
    let right = vec![0; 7500];
    let mut groups = merge_groups(&left, &right, Ord::cmp);
    let group = groups.next_back().unwrap();
    assert_eq!(group.left.len(), 6000);
    assert_eq!(group.right.len(), 7500);
    assert!(groups.next().is_none());
}

#[test]
fn every_direction_schedule_preserves_groups_and_their_original_slices() {
    let left = [1, 1, 3, 4, 4];
    let right = [0, 1, 2, 4, 4, 4];
    for schedule in 0..32 {
        let mut keys = 0..5;
        let mut groups = merge_groups(&left, &right, Ord::cmp);
        let mut remaining = left.len() + right.len();
        for step in 0..5 {
            let (group, key) = if schedule & (1 << step) == 0 {
                (groups.next().unwrap(), keys.next().unwrap())
            } else {
                (groups.next_back().unwrap(), keys.next_back().unwrap())
            };
            for (slice, input) in [(group.left, &left[..]), (group.right, &right[..])] {
                let from = input.partition_point(|v| *v < key);
                let to = input.partition_point(|v| *v <= key);
                assert_eq!(slice, &input[from..to]);
                if !slice.is_empty() {
                    assert_eq!(slice.as_ptr(), input[from..].as_ptr());
                }
                remaining -= slice.len();
            }
            assert_eq!(
                groups.size_hint(),
                (usize::from(remaining != 0), Some(remaining))
            );
        }
        assert!(groups.next_back().is_none());
    }
}

#[test]
fn peeks_survive_other_end_and_cached_last_group_is_shared() {
    use std::cell::Cell;
    let calls = Cell::new(0);
    let mut groups = merge_groups(&[1, 2, 3, 3], &[1, 2, 2, 3], |a, b| {
        calls.set(calls.get() + 1);
        a.cmp(b)
    });
    assert_eq!(calls.get(), 0);
    let first = groups.peek_front().unwrap();
    assert_eq!(groups.peek_back().unwrap().left, [3, 3]);
    let n = calls.get();
    assert_eq!(groups.next_back().unwrap().right, [3]);
    assert_eq!(groups.peek_front().unwrap().left, [1]);
    assert_eq!(calls.get(), n);
    assert_eq!(groups.next_back().unwrap().right, [2, 2]);
    let n = calls.get();
    assert_eq!(groups.peek_back().unwrap().right, [1]);
    assert_eq!(groups.next_back().unwrap().left, [1]);
    assert!(groups.peek_front().is_none() && groups.peek_back().is_none());
    assert_eq!(calls.get(), n);
    assert_eq!(first.right, [1]);
}

#[test]
fn comparator_unwind_keeps_both_cursors_and_the_other_cached_group() {
    use std::cell::Cell;
    use std::panic::{catch_unwind, AssertUnwindSafe};
    let armed = Cell::new(false);
    let mut groups = merge_groups(&[1, 2, 3], &[1, 2, 3], |a, b| {
        assert!(!armed.get(), "comparator panic");
        a.cmp(b)
    });
    let saved = groups.peek_back().unwrap();
    armed.set(true);
    assert!(catch_unwind(AssertUnwindSafe(|| groups.peek_front())).is_err());
    assert_eq!(groups.size_hint(), (1, Some(6)));
    assert_eq!(groups.next_back().unwrap().left, saved.left);
    armed.set(false);
    assert_eq!(groups.next().unwrap().right, [1]);
    assert_eq!(groups.next().unwrap().right, [2]);
}

#[test]
fn comparison_budget_tracks_the_returned_group_not_the_unread_tail() {
    use std::cell::Cell;
    let data: Vec<u32> = (0..100000).collect();
    let calls = Cell::new(0usize);
    let mut g = merge_groups(&data, &[], |a, b| {
        calls.set(calls.get() + 1);
        a.cmp(b)
    });
    for i in 0..64 {
        calls.set(0);
        let k = if i % 2 == 0 { g.next() } else { g.next_back() }.unwrap();
        assert_eq!(k.left.len(), 1);
        assert!(
            calls.get() <= 9,
            "singleton lookups used {} comparisons",
            calls.get()
        );
    }
    // A very long equal group is the opposite boundary of the same contract.
    let huge = vec![(); usize::MAX];
    let mut g = merge_groups(&huge, &[()], |_, _| {
        let n = calls.get() + 1;
        calls.set(n);
        assert!(n <= 7 + 2 * (usize::BITS as usize + 1));
        std::cmp::Ordering::Equal
    });
    calls.set(0);
    assert_eq!(g.size_hint(), (1, None));
    let last = g.peek_back().unwrap();
    assert_eq!((last.left.len(), last.right.len()), (usize::MAX, 1));
    let n = calls.get();
    assert_eq!(g.next().unwrap().left.len(), usize::MAX);
    assert_eq!(calls.get(), n);
    assert_eq!(g.size_hint(), (0, Some(0)));
}
