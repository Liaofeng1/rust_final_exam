```rust
#![no_std]
#![no_implicit_prelude]
#![deny(warnings)]

use core::option::Option;
use core::option::Option::{None, Some};

/// Iterator that lends out items which borrow from the iterator itself.
pub trait LendingIterator {
    /// Type of the item that `next` lends out.
    type Item<'a>
    where
        Self: 'a;

    /// Lends out the next item, or `None` once everything is exhausted.
    fn next(&mut self) -> Option<Self::Item<'_>>;
}

/// Fixed width, non-overlapping windows over a mutable slice.
///
/// The input is cut into windows of `width` elements each. A trailing run of
/// fewer than `width` elements is left untouched and never produced. `next`
/// lends out the left most window that is still available while `next_back`
/// lends out the right most one, so the two ends never overlap and every
/// window is produced exactly once.
pub struct WindowsMut<'a, T> {
    /// The whole input; only `data[front..end]` still holds windows.
    data: &'a mut [T],
    width: usize,
    front: usize,
    end: usize,
}

impl<'a, T> WindowsMut<'a, T> {
    /// Builds the window iterator over `data`.
    ///
    /// No window exists when `width` is zero or larger than `data.len()`.
    pub fn new(data: &'a mut [T], width: usize) -> Self {
        let end = if width == 0 {
            0
        } else {
            (data.len() / width) * width
        };
        WindowsMut {
            data,
            width,
            front: 0,
            end,
        }
    }

    /// Lends out the left most window which has not been produced yet.
    pub fn next(&mut self) -> Option<&mut [T]> {
        let width = self.width;
        if width == 0 || self.end - self.front < width {
            return None;
        }
        let start = self.front;
        let stop = start + width;
        self.front = stop;
        Some(&mut self.data[start..stop])
    }

    /// Lends out the right most window which has not been produced yet.
    pub fn next_back(&mut self) -> Option<&mut [T]> {
        let width = self.width;
        if width == 0 || self.end - self.front < width {
            return None;
        }
        let stop = self.end;
        let start = stop - width;
        self.end = start;
        Some(&mut self.data[start..stop])
    }

    /// Amount of windows that are still to be produced.
    pub fn len(&self) -> usize {
        if self.width == 0 {
            0
        } else {
            (self.end - self.front) / self.width
        }
    }

    /// Whether every window has been produced already.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Splits the windows which are still available into two halves.
    ///
    /// The first half owns the `at` left most remaining windows, the second
    /// half owns all other remaining windows. Both halves keep the same width
    /// and can be advanced independently; the slices they produce point into
    /// the original data and never overlap.
    ///
    /// Panics when `at` is greater than `len()`.
    pub fn split_at(self, at: usize) -> (Self, Self) {
        let remaining = self.len();
        if at > remaining {
            core::panic!("WindowsMut::split_at: at is greater than len()");
        }
        let WindowsMut {
            data,
            width,
            front,
            end,
        } = self;
        let split = front + at * width;
        let (left_data, right_data) = data.split_at_mut(split);
        let left = WindowsMut {
            data: left_data,
            width,
            front,
            end: split,
        };
        let right = WindowsMut {
            data: right_data,
            width,
            front: 0,
            end: end - split,
        };
        (left, right)
    }
}

impl<'a, T> LendingIterator for WindowsMut<'a, T> {
    type Item<'b> = &'b mut [T]
    where
        Self: 'b;

    fn next(&mut self) -> Option<Self::Item<'_>> {
        WindowsMut::next(self)
    }
}
```