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
        let mut equal = |x: &&T| (self.compare)(x, pivot) == Ordering::Equal;
        let sizes = if back {
            (
                self.left.iter().rev().take_while(&mut equal).count(),
                self.right.iter().rev().take_while(&mut equal).count(),
            )
        } else {
            (
                self.left.iter().take_while(&mut equal).count(),
                self.right.iter().take_while(&mut equal).count(),
            )
        };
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
