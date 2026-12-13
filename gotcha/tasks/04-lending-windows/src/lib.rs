#![no_std]
#![no_implicit_prelude]
#![forbid(unsafe_code)]
#![deny(warnings)]
use ::core::option::Option;
use ::core::option::Option::{None, Some};

pub trait LendingIterator {
    type Item<'a>
    where
        Self: 'a;

    fn next(&mut self) -> Option<Self::Item<'_>>;
}

pub struct WindowsMut<'a, T> {
    rest: Option<&'a mut [T]>,
    width: usize,
    len: usize,
}

impl<'a, T> WindowsMut<'a, T> {
    pub fn new(data: &'a mut [T], width: usize) -> Self {
        let len = if width == 0 { 0 } else { data.len() / width };
        let used = len * width;
        let (rest, _) = data.split_at_mut(used);
        Self {
            rest: Some(rest),
            width,
            len,
        }
    }

    pub fn next_back(&mut self) -> Option<&mut [T]> {
        if self.len == 0 {
            return None;
        }
        let rest = self.rest.take().unwrap();
        let cut = rest.len() - self.width;
        let (head, tail) = rest.split_at_mut(cut);
        self.rest = Some(head);
        self.len -= 1;
        Some(tail)
    }

    pub fn split_at(mut self, at: usize) -> (Self, Self) {
        if at > self.len { ::core::panic!("at out of range"); }
        let rest = self.rest.take().unwrap();
        let (left, right) = rest.split_at_mut(at * self.width);
        (
            Self {
                rest: Some(left),
                width: self.width,
                len: at,
            },
            Self {
                rest: Some(right),
                width: self.width,
                len: self.len - at,
            },
        )
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

impl<'a, T> LendingIterator for WindowsMut<'a, T> {
    type Item<'b>
        = &'b mut [T]
    where
        Self: 'b;

    fn next(&mut self) -> Option<Self::Item<'_>> {
        if self.len == 0 {
            return None;
        }
        let rest = self.rest.take().unwrap();
        let (head, tail) = rest.split_at_mut(self.width);
        self.rest = Some(tail);
        self.len -= 1;
        Some(head)
    }
}
