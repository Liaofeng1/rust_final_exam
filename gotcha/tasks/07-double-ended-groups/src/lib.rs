#![forbid(unsafe_code)]

use std::cmp::Ordering;
use std::iter::FusedIterator;

pub struct Group<'a, T> {
    pub left: &'a [T],
    pub right: &'a [T],
}
pub struct Groups<'a, T, F> {
    left: &'a [T],
    right: &'a [T],
    compare: F,
    front: Option<(usize, usize)>,
    back: Option<(usize, usize)>,
}
pub fn merge_groups<'a, T, F>(left: &'a [T], right: &'a [T], compare: F) -> Groups<'a, T, F>
where
    F: FnMut(&T, &T) -> Ordering,
{
    Groups {
        left,
        right,
        compare,
        front: None,
        back: None,
    }
}

// Locate a contiguous matching prefix in work proportional to the log of its length.
fn prefix_len(len: usize, mut matches: impl FnMut(usize) -> bool) -> usize {
    let mut lo = 0usize;
    let mut end = 1usize.min(len);
    while lo < end && matches(end - 1) {
        lo = end;
        if lo == len {
            return len;
        }
        end = end.saturating_mul(2).min(len);
    }
    // end-1 is the first tested nonmatch; no need to compare it again.
    let mut hi = end.saturating_sub(1);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if matches(mid) {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    lo
}
impl<'a, T, F: FnMut(&T, &T) -> Ordering> Groups<'a, T, F> {
    fn lengths(&mut self, back: bool) -> Option<(usize, usize)> {
        if let Some(cached) = if back { self.back } else { self.front } {
            return Some(cached);
        }
        let (a, b) = if back {
            (self.left.last(), self.right.last())
        } else {
            (self.left.first(), self.right.first())
        };
        let pivot = match (a, b) {
            (None, None) => return None,
            (Some(x), None) | (None, Some(x)) => x,
            (Some(x), Some(y)) => {
                let order = (self.compare)(x, y);
                if (back && order.is_lt()) || (!back && order.is_gt()) {
                    y
                } else {
                    x
                }
            }
        };
        let mut count = |slice: &[T]| {
            prefix_len(slice.len(), |i| {
                let idx = if back { slice.len() - 1 - i } else { i };
                (self.compare)(&slice[idx], pivot) == Ordering::Equal
            })
        };
        let sizes = (count(self.left), count(self.right));
        let covers_all = sizes == (self.left.len(), self.right.len());
        if !back || covers_all {
            self.front = Some(sizes);
        }
        if back || covers_all {
            self.back = Some(sizes);
        }
        Some(sizes)
    }

    pub fn peek_front(&mut self) -> Option<Group<'a, T>> {
        let (l, r) = self.lengths(false)?;
        Some(Group {
            left: &self.left[..l],
            right: &self.right[..r],
        })
    }

    pub fn peek_back(&mut self) -> Option<Group<'a, T>> {
        let (l, r) = self.lengths(true)?;
        Some(Group {
            left: &self.left[self.left.len() - l..],
            right: &self.right[self.right.len() - r..],
        })
    }
}

impl<'a, T, F: FnMut(&T, &T) -> Ordering> Iterator for Groups<'a, T, F> {
    type Item = Group<'a, T>;
    fn next(&mut self) -> Option<Self::Item> {
        let group = self.peek_front()?;
        self.left = &self.left[group.left.len()..];
        self.right = &self.right[group.right.len()..];
        self.front = None;
        if self.back == Some((self.left.len(), self.right.len())) {
            self.front = self.back;
        }
        if self.left.is_empty() && self.right.is_empty() {
            self.back = None;
        }
        Some(group)
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        (
            usize::from(!self.left.is_empty() || !self.right.is_empty()),
            self.left.len().checked_add(self.right.len()),
        )
    }
}
impl<T, F: FnMut(&T, &T) -> Ordering> DoubleEndedIterator for Groups<'_, T, F> {
    fn next_back(&mut self) -> Option<Self::Item> {
        let group = self.peek_back()?;
        self.left = &self.left[..self.left.len() - group.left.len()];
        self.right = &self.right[..self.right.len() - group.right.len()];
        self.back = None;
        if self.front == Some((self.left.len(), self.right.len())) {
            self.back = self.front;
        }
        if self.left.is_empty() && self.right.is_empty() {
            self.front = None;
        }
        Some(group)
    }
}
impl<T, F: FnMut(&T, &T) -> Ordering> FusedIterator for Groups<'_, T, F> {}
