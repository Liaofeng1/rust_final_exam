use std::cmp::Ordering;
use std::iter::FusedIterator;

/// 一次归并得到的同键分组，两侧切片直接借用原输入中的连续区域。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Group<'a, T> {
    pub left: &'a [T],
    pub right: &'a [T],
}

/// 双端归并同键组迭代器（私有字段）。
pub struct Groups<'a, T, F> {
    left: &'a [T],
    right: &'a [T],
    compare: F,
    front: Option<Group<'a, T>>,
    back: Option<Group<'a, T>>,
}

/// 用 `compare` 给出的全预序关系，把两个已排序切片归并成同键分组序列。
/// 构造时不调用比较器。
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

// ---------------------------------------------------------------------------
// 连续同键段长度的查找：先倍增（gallop）定区间，再二分定边界。
// 代价只依赖结果长度 a：至多 2 * bits(a) 次比较。
// ---------------------------------------------------------------------------

/// `s` 非空；返回以 `s[0]` 开头的同键段长度。
fn front_run_len<T, F>(s: &[T], compare: &mut F) -> usize
where
    F: FnMut(&T, &T) -> Ordering,
{
    let n = s.len();
    let pivot = &s[0];
    // 不变式：lo < a <= hi
    let mut lo = 0usize;
    let mut hi = n;
    let mut probe = 1usize;
    while probe < n {
        if compare(&s[probe], pivot) == Ordering::Equal {
            lo = probe;
            probe = probe.saturating_mul(2);
        } else {
            hi = probe;
            break;
        }
    }
    while lo + 1 < hi {
        let mid = lo + (hi - lo) / 2;
        if compare(&s[mid], pivot) == Ordering::Equal {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    hi
}

/// `s` 非空；返回以 `s[len-1]` 结尾的同键段长度。
fn back_run_len<T, F>(s: &[T], compare: &mut F) -> usize
where
    F: FnMut(&T, &T) -> Ordering,
{
    let n = s.len();
    let last = n - 1;
    let pivot = &s[last];
    let mut lo = 0usize;
    let mut hi = n;
    let mut probe = 1usize;
    while probe < n {
        let idx = last - probe;
        if compare(&s[idx], pivot) == Ordering::Equal {
            lo = probe;
            probe = probe.saturating_mul(2);
        } else {
            hi = probe;
            break;
        }
    }
    while lo + 1 < hi {
        let mid = lo + (hi - lo) / 2;
        let idx = last - mid;
        if compare(&s[idx], pivot) == Ordering::Equal {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    hi
}

/// 剩余内容里的最小键组（不修改任何状态，比较器 panic 时输入原封不动）。
fn front_group<'a, T, F>(left: &'a [T], right: &'a [T], compare: &mut F) -> Option<Group<'a, T>>
where
    F: FnMut(&T, &T) -> Ordering,
{
    if left.is_empty() {
        if right.is_empty() {
            return None;
        }
        let b = front_run_len(right, compare);
        return Some(Group { left: &[], right: &right[..b] });
    }
    if right.is_empty() {
        let a = front_run_len(left, compare);
        return Some(Group { left: &left[..a], right: &[] });
    }
    // 两侧都非空：一次比较即可确定键来自哪边。
    match compare(&left[0], &right[0]) {
        Ordering::Equal => {
            let a = front_run_len(left, compare);
            let b = front_run_len(right, compare);
            Some(Group { left: &left[..a], right: &right[..b] })
        }
        Ordering::Less => {
            // 左边的键更小，右边所有元素都严格更大，故右侧组为空。
            let a = front_run_len(left, compare);
            Some(Group { left: &left[..a], right: &[] })
        }
        Ordering::Greater => {
            let b = front_run_len(right, compare);
            Some(Group { left: &[], right: &right[..b] })
        }
    }
}

/// 剩余内容里的最大键组（不修改任何状态）。
fn back_group<'a, T, F>(left: &'a [T], right: &'a [T], compare: &mut F) -> Option<Group<'a, T>>
where
    F: FnMut(&T, &T) -> Ordering,
{
    if left.is_empty() {
        if right.is_empty() {
            return None;
        }
        let b = back_run_len(right, compare);
        return Some(Group { left: &[], right: &right[right.len() - b..] });
    }
    if right.is_empty() {
        let a = back_run_len(left, compare);
        return Some(Group { left: &left[left.len() - a..], right: &[] });
    }
    let ln = left.len();
    let rn = right.len();
    match compare(&left[ln - 1], &right[rn - 1]) {
        Ordering::Equal => {
            let a = back_run_len(left, compare);
            let b = back_run_len(right, compare);
            Some(Group { left: &left[ln - a..], right: &right[rn - b..] })
        }
        Ordering::Greater => {
            let a = back_run_len(left, compare);
            Some(Group { left: &left[ln - a..], right: &[] })
        }
        Ordering::Less => {
            let b = back_run_len(right, compare);
            Some(Group { left: &[], right: &right[rn - b..] })
        }
    }
}

// ---------------------------------------------------------------------------
// 迭代器本体
// ---------------------------------------------------------------------------

impl<'a, T, F> Groups<'a, T, F>
where
    F: FnMut(&T, &T) -> Ordering,
{
    fn is_exhausted(&self) -> bool {
        self.left.is_empty() && self.right.is_empty()
    }

    /// `g` 是否覆盖剩余的全部元素（即剩余元素恰好是这一组）。
    fn spans_all(&self, g: &Group<'a, T>) -> bool {
        g.left.len() == self.left.len() && g.right.len() == self.right.len()
    }

    fn clear_cache(&mut self) {
        self.front = None;
        self.back = None;
    }

    fn exhaust(&mut self) {
        self.clear_cache();
        self.left = &self.left[self.left.len()..];
        self.right = &self.right[self.right.len()..];
    }

    /// 从前面取走 `g`（`g` 必须是当前剩余内容的前缀组）。
    fn pop_front(&mut self, g: Group<'a, T>) {
        if self.spans_all(&g) {
            self.exhaust();
            return;
        }
        let l = g.left.len().min(self.left.len());
        let r = g.right.len().min(self.right.len());
        self.left = &self.left[l..];
        self.right = &self.right[r..];
        if self.is_exhausted() {
            self.clear_cache();
        }
    }

    /// 从后面取走 `g`（`g` 必须是当前剩余内容的后缀组）。
    fn pop_back(&mut self, g: Group<'a, T>) {
        if self.spans_all(&g) {
            self.exhaust();
            return;
        }
        let l = g.left.len().min(self.left.len());
        let r = g.right.len().min(self.right.len());
        self.left = &self.left[..self.left.len() - l];
        self.right = &self.right[..self.right.len() - r];
        if self.is_exhausted() {
            self.clear_cache();
        }
    }

    fn advance_front(&mut self) -> Option<Group<'a, T>> {
        if self.is_exhausted() {
            self.clear_cache();
            return None;
        }
        // 同端已预览：零比较。
        if let Some(g) = self.front {
            self.front = None;
            self.pop_front(g);
            return Some(g);
        }
        // 剩余整体是一组，且已在另一端预览过：零比较。
        if let Some(h) = self.back {
            if self.spans_all(&h) {
                self.back = None;
                self.pop_front(h);
                return Some(h);
            }
        }
        let left = self.left;
        let right = self.right;
        let g = front_group(left, right, &mut self.compare)?;
        self.pop_front(g);
        Some(g)
    }

    fn advance_back(&mut self) -> Option<Group<'a, T>> {
        if self.is_exhausted() {
            self.clear_cache();
            return None;
        }
        if let Some(h) = self.back {
            self.back = None;
            self.pop_back(h);
            return Some(h);
        }
        if let Some(g) = self.front {
            if self.spans_all(&g) {
                self.front = None;
                self.pop_back(g);
                return Some(g);
            }
        }
        let left = self.left;
        let right = self.right;
        let h = back_group(left, right, &mut self.compare)?;
        self.pop_back(h);
        Some(h)
    }

    /// 查看下一个分组而不消费；不调用比较器的缓存命中规则见实现。
    pub fn peek_front(&mut self) -> Option<Group<'a, T>> {
        if self.is_exhausted() {
            self.clear_cache();
            return None;
        }
        if let Some(g) = self.front {
            return Some(g);
        }
        if let Some(h) = self.back {
            if self.spans_all(&h) {
                self.front = Some(h);
                return Some(h);
            }
        }
        let left = self.left;
        let right = self.right;
        let g = front_group(left, right, &mut self.compare)?;
        self.front = Some(g);
        Some(g)
    }

    /// 查看上一个分组而不消费。
    pub fn peek_back(&mut self) -> Option<Group<'a, T>> {
        if self.is_exhausted() {
            self.clear_cache();
            return None;
        }
        if let Some(h) = self.back {
            return Some(h);
        }
        if let Some(g) = self.front {
            if self.spans_all(&g) {
                self.back = Some(g);
                return Some(g);
            }
        }
        let left = self.left;
        let right = self.right;
        let h = back_group(left, right, &mut self.compare)?;
        self.back = Some(h);
        Some(h)
    }
}

impl<'a, T, F> Iterator for Groups<'a, T, F>
where
    F: FnMut(&T, &T) -> Ordering,
{
    type Item = Group<'a, T>;

    fn next(&mut self) -> Option<Group<'a, T>> {
        self.advance_front()
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        if self.is_exhausted() {
            (0, Some(0))
        } else {
            (1, self.left.len().checked_add(self.right.len()))
        }
    }
}

impl<'a, T, F> DoubleEndedIterator for Groups<'a, T, F>
where
    F: FnMut(&T, &T) -> Ordering,
{
    fn next_back(&mut self) -> Option<Group<'a, T>> {
        self.advance_back()
    }
}

impl<'a, T, F> FusedIterator for Groups<'a, T, F> where F: FnMut(&T, &T) -> Ordering {}
