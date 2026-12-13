use std::cmp::Ordering;
use std::fmt;
use std::iter::FusedIterator;

/// 同一键在两个输入中的连续分组。
///
/// `left`、`right` 直接借用原输入中的连续区域，保留原位置与顺序；
/// 某一边可能是空切片（该键只出现在另一边）。
#[derive(Debug)]
pub struct Group<'a, T> {
    pub left: &'a [T],
    pub right: &'a [T],
}

impl<'a, T> Copy for Group<'a, T> {}

impl<'a, T> Clone for Group<'a, T> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<'a, T: PartialEq> PartialEq for Group<'a, T> {
    fn eq(&self, other: &Self) -> bool {
        self.left == other.left && self.right == other.right
    }
}

impl<'a, T: Eq> Eq for Group<'a, T> {}

/// 一个分组在两个输入中的绝对下标区间：`left[l0..l1]`、`right[r0..r1]`。
#[derive(Clone, Copy, PartialEq, Eq)]
struct Span {
    l0: usize,
    l1: usize,
    r0: usize,
    r1: usize,
}

/// `key` 是 `slice` 靠近 `from_end` 那一端的元素，返回该端与 `key` 比较为
/// `Equal` 的连续长度（有序性保证这样的元素构成端点处的连续段）。
///
/// 先按 1,2,4,… 扩张出上界，再二分定位边界，比较次数约 `2*bits(长度)` 以内；
/// 所有下标运算都避免溢出（切片长度可接近 `usize::MAX`）。
fn equal_run<T, F>(slice: &[T], key: &T, from_end: bool, compare: &mut F) -> usize
where
    F: FnMut(&T, &T) -> Ordering,
{
    let n = slice.len();
    if n == 0 {
        return 0;
    }
    let index = |i: usize| if from_end { n - 1 - i } else { i };

    // 不变量：真实长度落在 [lo, hi]。
    let mut lo = 1usize;
    let mut hi = n;
    let mut probe = 1usize;
    while probe < hi {
        if compare(&slice[index(probe)], key) == Ordering::Equal {
            lo = probe + 1;
            match probe.checked_mul(2) {
                Some(next) if next < hi => probe = next,
                _ => break,
            }
        } else {
            hi = probe;
            break;
        }
    }
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if compare(&slice[index(mid)], key) == Ordering::Equal {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    lo
}

/// 剩余部分最小键在两边的连续长度。
fn front_runs<T, F>(left: &[T], right: &[T], compare: &mut F) -> (usize, usize)
where
    F: FnMut(&T, &T) -> Ordering,
{
    match (left.first(), right.first()) {
        (None, None) => (0, 0),
        (Some(l), None) => (equal_run(left, l, false, compare), 0),
        (None, Some(r)) => (0, equal_run(right, r, false, compare)),
        (Some(l), Some(r)) => match compare(l, r) {
            Ordering::Less => (equal_run(left, l, false, compare), 0),
            Ordering::Equal => (
                equal_run(left, l, false, compare),
                equal_run(right, r, false, compare),
            ),
            Ordering::Greater => (0, equal_run(right, r, false, compare)),
        },
    }
}

/// 剩余部分最大键在两边的连续长度。
fn back_runs<T, F>(left: &[T], right: &[T], compare: &mut F) -> (usize, usize)
where
    F: FnMut(&T, &T) -> Ordering,
{
    match (left.last(), right.last()) {
        (None, None) => (0, 0),
        (Some(l), None) => (equal_run(left, l, true, compare), 0),
        (None, Some(r)) => (0, equal_run(right, r, true, compare)),
        (Some(l), Some(r)) => match compare(l, r) {
            Ordering::Greater => (equal_run(left, l, true, compare), 0),
            Ordering::Equal => (
                equal_run(left, l, true, compare),
                equal_run(right, r, true, compare),
            ),
            Ordering::Less => (0, equal_run(right, r, true, compare)),
        },
    }
}

/// 双端分组迭代器：`left`/`right` 未取走的部分用绝对下标表示。
pub struct Groups<'a, T, F> {
    left: &'a [T],
    right: &'a [T],
    l_lo: usize,
    l_hi: usize,
    r_lo: usize,
    r_hi: usize,
    /// 端点处已经查明、尚未取走的组（零比较缓存）。
    front: Option<Span>,
    back: Option<Span>,
    compare: F,
}

pub fn merge_groups<'a, T, F>(left: &'a [T], right: &'a [T], compare: F) -> Groups<'a, T, F>
where
    F: FnMut(&T, &T) -> Ordering,
{
    Groups {
        left,
        right,
        l_lo: 0,
        l_hi: left.len(),
        r_lo: 0,
        r_hi: right.len(),
        front: None,
        back: None,
        compare,
    }
}

impl<'a, T, F> Groups<'a, T, F> {
    #[inline]
    fn exhausted(&self) -> bool {
        self.l_lo == self.l_hi && self.r_lo == self.r_hi
    }

    #[inline]
    fn covers_all(&self, s: Span) -> bool {
        s.l0 == self.l_lo && s.l1 == self.l_hi && s.r0 == self.r_lo && s.r1 == self.r_hi
    }

    #[inline]
    fn group_of(&self, s: Span) -> Group<'a, T> {
        let left: &'a [T] = self.left;
        let right: &'a [T] = self.right;
        Group {
            left: &left[s.l0..s.l1],
            right: &right[s.r0..s.r1],
        }
    }

    /// 取走一组后：若另一端缓存的组正好覆盖全部剩余内容，
    /// 它同时也是这一端的组，两端都可以零比较。
    fn sync(&mut self) {
        if let Some(s) = self.back {
            if self.covers_all(s) {
                self.front = Some(s);
            }
        }
        if let Some(s) = self.front {
            if self.covers_all(s) {
                self.back = Some(s);
            }
        }
    }
}

impl<'a, T, F> Groups<'a, T, F>
where
    F: FnMut(&T, &T) -> Ordering,
{
    /// 查看下一个（最小键）组，不消费。
    pub fn peek_front(&mut self) -> Option<Group<'a, T>> {
        let s = self.span_front()?;
        Some(self.group_of(s))
    }

    /// 查看上一个（最大键）组，不消费。
    pub fn peek_back(&mut self) -> Option<Group<'a, T>> {
        let s = self.span_back()?;
        Some(self.group_of(s))
    }

    /// 定位前端的组；比较器 panic 时不改动任何状态。
    fn span_front(&mut self) -> Option<Span> {
        if self.exhausted() {
            return None;
        }
        if let Some(s) = self.front {
            return Some(s);
        }
        if let Some(s) = self.back {
            if self.covers_all(s) {
                self.front = Some(s);
                return Some(s);
            }
        }
        let left: &'a [T] = self.left;
        let right: &'a [T] = self.right;
        let l_lo = self.l_lo;
        let l_hi = self.l_hi;
        let r_lo = self.r_lo;
        let r_hi = self.r_hi;
        let (a, b) = front_runs(&left[l_lo..l_hi], &right[r_lo..r_hi], &mut self.compare);
        let s = Span {
            l0: l_lo,
            l1: l_lo + a,
            r0: r_lo,
            r1: r_lo + b,
        };
        self.front = Some(s);
        if self.covers_all(s) {
            self.back = Some(s);
        }
        Some(s)
    }

    /// 定位后端的组；比较器 panic 时不改动任何状态。
    fn span_back(&mut self) -> Option<Span> {
        if self.exhausted() {
            return None;
        }
        if let Some(s) = self.back {
            return Some(s);
        }
        if let Some(s) = self.front {
            if self.covers_all(s) {
                self.back = Some(s);
                return Some(s);
            }
        }
        let left: &'a [T] = self.left;
        let right: &'a [T] = self.right;
        let l_lo = self.l_lo;
        let l_hi = self.l_hi;
        let r_lo = self.r_lo;
        let r_hi = self.r_hi;
        let (a, b) = back_runs(&left[l_lo..l_hi], &right[r_lo..r_hi], &mut self.compare);
        let s = Span {
            l0: l_hi - a,
            l1: l_hi,
            r0: r_hi - b,
            r1: r_hi,
        };
        self.back = Some(s);
        if self.covers_all(s) {
            self.front = Some(s);
        }
        Some(s)
    }
}

impl<'a, T, F> Iterator for Groups<'a, T, F>
where
    F: FnMut(&T, &T) -> Ordering,
{
    type Item = Group<'a, T>;

    fn next(&mut self) -> Option<Group<'a, T>> {
        let s = self.span_front()?;
        self.l_lo = s.l1;
        self.r_lo = s.r1;
        self.front = None;
        if self.back == Some(s) {
            self.back = None;
        }
        self.sync();
        Some(self.group_of(s))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let l = self.l_hi - self.l_lo;
        let r = self.r_hi - self.r_lo;
        match l.checked_add(r) {
            Some(0) => (0, Some(0)),
            Some(total) => (1, Some(total)),
            None => (1, None),
        }
    }
}

impl<'a, T, F> DoubleEndedIterator for Groups<'a, T, F>
where
    F: FnMut(&T, &T) -> Ordering,
{
    fn next_back(&mut self) -> Option<Group<'a, T>> {
        let s = self.span_back()?;
        self.l_hi = s.l0;
        self.r_hi = s.r0;
        self.back = None;
        if self.front == Some(s) {
            self.front = None;
        }
        self.sync();
        Some(self.group_of(s))
    }
}

impl<'a, T, F> FusedIterator for Groups<'a, T, F> where F: FnMut(&T, &T) -> Ordering {}

impl<'a, T: fmt::Debug, F> fmt::Debug for Groups<'a, T, F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let left: &'a [T] = self.left;
        let right: &'a [T] = self.right;
        f.debug_struct("Groups")
            .field("left", &left[self.l_lo..self.l_hi])
            .field("right", &right[self.r_lo..self.r_hi])
            .finish()
    }
}
