```rust
#![no_std]
#![no_implicit_prelude]
#![deny(warnings)]

use core::option::{None, Option, Some};

pub trait LendingIterator {
    type Item<'a>
    where
        Self: 'a;

    fn next(&mut self) -> Option<Self::Item<'_>>;
}

pub struct WindowsMut<'a, T> {
    data: &'a mut [T],
    width: usize,
    start: usize,
    count: usize,
}

impl<'a, T> WindowsMut<'a, T> {
    pub fn new(data: &'a mut [T], width: usize) -> WindowsMut<'a, T> {
        let count = if width == 0 { 0 } else { data.len() / width };
        WindowsMut {
            data,
            width,
            start: 0,
            count,
        }
    }

    pub fn next(&mut self) -> Option<&mut [T]> {
        self.next_window()
    }

    pub fn next_back(&mut self) -> Option<&mut [T]> {
        if self.count == 0 {
            return None;
        }
        let width = self.width;
        let start = self.start;
        let count = self.count;
        self.count = count - 1;
        let end = start + count * width;
        self.data.get_mut(end - width..end)
    }

    pub fn len(&self) -> usize {
        self.count
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub fn split_at(self, at: usize) -> (Self, Self) {
        let WindowsMut {
            data,
            width,
            start,
            count,
        } = self;
        if at > count {
            core::panic!("WindowsMut::split_at: index out of bounds");
        }
        let mid = start + at * width;
        let (left, right) = data.split_at_mut(mid);
        (
            WindowsMut {
                data: left,
                width,
                start,
                count: at,
            },
            WindowsMut {
                data: right,
                width,
                start: 0,
                count: count - at,
            },
        )
    }

    fn next_window(&mut self) -> Option<&mut [T]> {
        if self.count == 0 {
            return None;
        }
        let width = self.width;
        let start = self.start;
        self.start = start + width;
        self.count = self.count - 1;
        self.data.get_mut(start..start + width)
    }
}

impl<'a, T> LendingIterator for WindowsMut<'a, T> {
    type Item<'b> = &'b mut [T]
    where
        Self: 'b;

    fn next(&mut self) -> Option<Self::Item<'_>> {
        self.next_window()
    }
}
```