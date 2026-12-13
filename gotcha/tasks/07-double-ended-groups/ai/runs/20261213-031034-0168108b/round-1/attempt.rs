use std::cmp::Ordering;
use std::iter::FusedIterator;

/// 从两个输入切片中取出的同键连续分组。
///
/// 非空的片段直接借用原输入中的连续区域，保留原位置和顺序。
#[derive(Debug, PartialEq, Eq)]
pub struct Group<'a, T> {
    /// 该键在左输入中的连续片段（该键在左边不存在时为空切片）。
    pub left: &'a [T],
    /// 该键在右输入中的连续片段（该键在右边不存在时为空切片）。
    pub right: &'a [T],
}

impl<'a, T> Copy for Group<'a, T> {}

impl<'a, T> Clone for Group<'a, T> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

/// 一个分组在左右两侧各占多少个元素（相对剩余区间的某一端）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Run {
    left: usize,
    right: usize,
}

/// 双端惰性归并同键组的迭代器。
pub struct Groups<'a, T, F> {
    left: &'a [T],
    right: &'a [T],
    /// 剩余区间：left[l_lo..l_hi]、right[r_lo..r_hi]
    l_lo: usize,
    l_hi: usize,
    r_lo: usize,
    r_hi: usize,
    compare: F,
    /// 已成功预览的前端分组（相对当前剩余区间前端的长度）。
    front: Option<Run>,
    /// 已成功预览的后端分组（相对当前剩余区间后端的长度）。
    back: Option<Run>,
}

// ---------------------------------------------------------------------
// 连续同键段扫描
// ---------------------------------------------------------------------

/// s 前部与 s[0] 同键的元素个数。
fn scan_front<T, F>(s: &[T], compare: &mut F) -> usize
where
    F: FnMut(&T, &T) -> Ordering,
{
    if s.is_empty() {
        return 0;
    }
    let key = &s[0];
    let mut n = 1;
    while n < s.len() && compare(key, &s[n]) == Ordering::Equal {
        n += 1;
    }
    n
}

/// s 后部与 s[len-1] 同键的元素个数。
fn scan_back<T, F>(s: &[T], compare: &mut F) -> usize
where
    F: FnMut(&T, &T) -> Ordering,
{
    let len = s.len();
    if len == 0 {
        return 0;
    }
    let key = &s[len - 1];
    let mut n = 1;
    while n < len && compare(key, &s[len - 1 - n]) == Ordering::Equal {
        n += 1;
    }
    n
}

/// 剩余内容中最小键的分组（在左右两侧各占多少元素）。
fn run_at_front<T, F>(left: &[T], right: &[T], compare: &mut F) -> Run
where
    F: FnMut(&T, &T) -> Ordering,
{
    match (left.first(), right.first()) {
        (None, None) => Run { left: 0, right: 0 },
        (Some(_), None) => Run {
            left: scan_front(left, compare),
            right: 0,
        },
        (None, Some(_)) => Run {
            left: 0,
            right: scan_front(right, compare),
        },
        (Some(a), Some(b)) => match compare(a, b) {
            Ordering::Less => Run {
                left: scan_front(left, compare),
                right: 0,
            },
            Ordering::Greater => Run {
                left: 0,
                right: scan_front(right, compare),
            },
            Ordering::Equal => Run {
                left: scan_front(left, compare),
                right: scan_front(right, compare),
            },
        },
    }
}

/// 剩余内容中最大键的分组（在左右两侧各占多少元素）。
fn run_at_back<T, F>(left: &[T], right: &[T], compare: &mut F) -> Run
where
    F: FnMut(&T, &T) -> Ordering,
{
    match (left.last(), right.last()) {
        (None, None) => Run { left: 0, right: 0 },
        (Some(_), None) => Run {
            left: scan_back(left, compare),
            right: 0,
        },
        (None, Some(_)) => Run {
            left: 0,
            right: scan_back(right, compare),
        },
        (Some(a), Some(b)) => match compare(a, b) {
            Ordering::Less => Run {
                left: 0,
                right: scan_back(right, compare),
            },
            Ordering::Greater => Run {
                left: scan_back(left, compare),
                right: 0,
            },
            Ordering::Equal => Run {
                left: scan_back(left, compare),
                right: scan_back(right, compare),
            },
        },
    }
}

// ---------------------------------------------------------------------
// Groups 的基础操作（不触碰比较器）
// ---------------------------------------------------------------------

impl<'a, T, F> Groups<'a, T, F> {
    #[inline]
    fn left_len(&self) -> usize {
        self.l_hi - self.l_lo
    }

    #[inline]
    fn right_len(&self) -> usize {
        self.r_hi - self.r_lo
    }

    #[inline]
    fn is_done(&self) -> bool {
        self.l_lo == self.l_hi && self.r_lo == self.r_hi
    }

    /// 该分组是否覆盖全部剩余元素（即剩余元素只有一组）。
    #[inline]
    fn covers_all(&self, run: Run) -> bool {
        run.left == self.left_len() && run.right == self.right_len()
    }

    fn left_rest(&self) -> &'a [T] {
        let left: &'a [T] = self.left;
        &left[self.l_lo..self.l_hi]
    }

    fn right_rest(&self) -> &'a [T] {
        let right: &'a [T] = self.right;
        &right[self.r_lo..self.r_hi]
    }

    fn group_at_front(&self, run: Run) -> Group<'a, T> {
        let left: &'a [T] = self.left;
        let right: &'a [T] = self.right;
        Group {
            left: &left[self.l_lo..self.l_lo + run.left],
            right: &right[self.r_lo..self.r_lo + run.right],
        }
    }

    fn group_at_back(&self, run: Run) -> Group<'a, T> {
        let left: &'a [T] = self.left;
        let right: &'a [T] = self.right;
        Group {
            left: &left[self.l_hi - run.left..self.l_hi],
            right: &right[self.r_hi - run.right..self.r_hi],
        }
    }
}

// ---------------------------------------------------------------------
// 分组定位（可能调用比较器）与预览
// ---------------------------------------------------------------------

impl<'a, T, F> Groups<'a, T, F>
where
    F: FnMut(&T, &T) -> Ordering,
{
    /// 定位前端分组；若已缓存则零比较。比较器 panic 时不改动任何状态。
    fn resolve_front(&mut self) -> Option<Run> {
        if self.is_done() {
            return None;
        }
        if let Some(run) = self.front {
            return Some(run);
        }
        // 剩余元素恰好一组且已在后端预览过：直接复用，零比较。
        if let Some(run) = self.back {
            if self.covers_all(run) {
                self.front = Some(run);
                return Some(run);
            }
        }
        let left = self.left_rest();
        let right = self.right_rest();
        let run = run_at_front(left, right, &mut self.compare);
        self.front = Some(run);
        if self.covers_all(run) {
            self.back = Some(run);
        }
        Some(run)
    }

    /// 定位后端分组；若已缓存则零比较。比较器 panic 时不改动任何状态。
    fn resolve_back(&mut self) -> Option<Run> {
        if self.is_done() {
            return None;
        }
        if let Some(run) = self.back {
            return Some(run);
        }
        // 剩余元素恰好一组且已在前端预览过：直接复用，零比较。
        if let Some(run) = self.front {
            if self.covers_all(run) {
                self.back = Some(run);
                return Some(run);
            }
        }
        let left = self.left_rest();
        let right = self.right_rest();
        let run = run_at_back(left, right, &mut self.compare);
        self.back = Some(run);
        if self.covers_all(run) {
            self.front = Some(run);
        }
        Some(run)
    }

    /// 预览剩余内容中最小键的分组，不消费。
    pub fn peek_front(&mut self) -> Option<Group<'a, T>> {
        let run = self.resolve_front()?;
        Some(self.group_at_front(run))
    }

    /// 预览剩余内容中最大键的分组，不消费。
    pub fn peek_back(&mut self) -> Option<Group<'a, T>> {
        let run = self.resolve_back()?;
        Some(self.group_at_back(run))
    }
}

// ---------------------------------------------------------------------
// 迭代器实现
// ---------------------------------------------------------------------

impl<'a, T, F> Iterator for Groups<'a, T, F>
where
    F: FnMut(&T, &T) -> Ordering,
{
    type Item = Group<'a, T>;

    fn next(&mut self) -> Option<Group<'a, T>> {
        let run = self.resolve_front()?;
        let group = self.group_at_front(run);
        self.l_lo += run.left;
        self.r_lo += run.right;
        self.front = None;
        // 取走的键与后端缓存不同键时二者不相交，后端缓存依然有效；
        // 若取走的是全部剩余元素，则两个缓存一起作废。
        if self.is_done() {
            self.back = None;
        }
        Some(group)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let lower = if self.is_done() { 0 } else { 1 };
        let upper = self.left_len().checked_add(self.right_len());
        (lower, upper)
    }
}

impl<'a, T, F> DoubleEndedIterator for Groups<'a, T, F>
where
    F: FnMut(&T, &T) -> Ordering,
{
    fn next_back(&mut self) -> Option<Group<'a, T>> {
        let run = self.resolve_back()?;
        let group = self.group_at_back(run);
        self.l_hi -= run.left;
        self.r_hi -= run.right;
        self.back = None;
        // 同上：不同键不相交，前端缓存依然有效。
        if self.is_done() {
            self.front = None;
        }
        Some(group)
    }
}

impl<'a, T, F> FusedIterator for Groups<'a, T, F> where F: FnMut(&T, &T) -> Ordering {}

/// 以比较器定义的同键关系，对两个有序切片做双端分组归并。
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
        compare,
        front: None,
        back: None,
    }
}
