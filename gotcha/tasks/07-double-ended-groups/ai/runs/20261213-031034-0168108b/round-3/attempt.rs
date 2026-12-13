use std::cmp::Ordering;
use std::iter::FusedIterator;

/// 一个键在两个输入切片里的连续分组。
///
/// `left`、`right` 都是原始输入的子切片，保留原位置与顺序；某边没有该键时为空切片。
#[derive(Debug, PartialEq, Eq)]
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

/// 双端的同键分组迭代器，见 [`merge_groups`]。
///
/// 不分配堆内存，不克隆元素或回调；返回的切片都是原输入的子切片。
pub struct Groups<'a, T, F> {
    left: &'a [T],
    right: &'a [T],
    compare: F,
    /// 前端组在 `left`、`right` 当前前缀里的长度（一次成功预览的缓存）。
    front: Option<(usize, usize)>,
    /// 后端组在 `left`、`right` 当前后缀里的长度（一次成功预览的缓存）。
    back: Option<(usize, usize)>,
}

/// 用 `compare` 定义的同键关系（`Equal`），归并两个已排序的切片。
///
/// 构造时不调用比较器，第一次请求某个分组时才查找。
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

/// 从头开始数出与 `s[0]` 同键的连续元素个数，`s` 非空时结果 >= 1。
#[inline]
fn run_front<T, F>(s: &[T], compare: &mut F) -> usize
where
    F: FnMut(&T, &T) -> Ordering,
{
    if s.is_empty() {
        return 0;
    }
    let mut n = 1;
    while n < s.len() {
        if compare(&s[n], &s[n - 1]) != Ordering::Equal {
            break;
        }
        n += 1;
    }
    n
}

/// 从尾开始数出与 `s[len-1]` 同键的连续元素个数，`s` 非空时结果 >= 1。
#[inline]
fn run_back<T, F>(s: &[T], compare: &mut F) -> usize
where
    F: FnMut(&T, &T) -> Ordering,
{
    if s.is_empty() {
        return 0;
    }
    let mut n = 1;
    while n < s.len() {
        let end = s.len() - n;
        if compare(&s[end - 1], &s[end]) != Ordering::Equal {
            break;
        }
        n += 1;
    }
    n
}

impl<'a, T, F> Groups<'a, T, F>
where
    F: FnMut(&T, &T) -> Ordering,
{
    #[inline]
    fn exhausted(&self) -> bool {
        self.left.is_empty() && self.right.is_empty()
    }

    /// 若某个已缓存的分组恰好覆盖全部剩余元素，则剩下的就只有这一组。
    #[inline]
    fn cached_whole(&self) -> Option<(usize, usize)> {
        let ll = self.left.len();
        let rl = self.right.len();
        if let Some((la, rb)) = self.front {
            if la == ll && rb == rl {
                return Some((la, rb));
            }
        }
        if let Some((la, rb)) = self.back {
            if la == ll && rb == rl {
                return Some((la, rb));
            }
        }
        None
    }

    /// 计算前端组在两边前缀里的长度。仅调用比较器，不改动任何状态。
    fn compute_front(&mut self) -> (usize, usize) {
        let left = self.left;
        let right = self.right;
        let compare = &mut self.compare;
        match (left.first(), right.first()) {
            (None, None) => (0, 0),
            (Some(_), None) => (run_front(left, compare), 0),
            (None, Some(_)) => (0, run_front(right, compare)),
            (Some(l), Some(r)) => match compare(l, r) {
                Ordering::Less => (run_front(left, compare), 0),
                Ordering::Greater => (0, run_front(right, compare)),
                Ordering::Equal => (run_front(left, compare), run_front(right, compare)),
            },
        }
    }

    /// 计算后端组在两边后缀里的长度。仅调用比较器，不改动任何状态。
    fn compute_back(&mut self) -> (usize, usize) {
        let left = self.left;
        let right = self.right;
        let compare = &mut self.compare;
        match (left.last(), right.last()) {
            (None, None) => (0, 0),
            (Some(_), None) => (run_back(left, compare), 0),
            (None, Some(_)) => (0, run_back(right, compare)),
            (Some(l), Some(r)) => match compare(l, r) {
                Ordering::Less => (0, run_back(right, compare)),
                Ordering::Greater => (run_back(left, compare), 0),
                Ordering::Equal => (run_back(left, compare), run_back(right, compare)),
            },
        }
    }

    /// 取出前端组的长度：优先用同端缓存，其次用覆盖全体的缓存，最后才查找。
    #[inline]
    fn front_lens(&mut self) -> (usize, usize) {
        if let Some(v) = self.front {
            return v;
        }
        if let Some(v) = self.cached_whole() {
            self.front = Some(v);
            return v;
        }
        let v = self.compute_front();
        self.front = Some(v);
        v
    }

    /// 取出后端组的长度：优先用同端缓存，其次用覆盖全体的缓存，最后才查找。
    #[inline]
    fn back_lens(&mut self) -> (usize, usize) {
        if let Some(v) = self.back {
            return v;
        }
        if let Some(v) = self.cached_whole() {
            self.back = Some(v);
            return v;
        }
        let v = self.compute_back();
        self.back = Some(v);
        v
    }

    /// 从前端取走一组（不比较，除必要的查找外）。
    fn take_front(&mut self) -> Option<Group<'a, T>> {
        if self.exhausted() {
            return None;
        }
        let (la, rb) = self.front_lens();
        let left = self.left;
        let right = self.right;
        self.left = &left[la..];
        self.right = &right[rb..];
        self.front = None;
        self.invalidate_back();
        Some(Group {
            left: &left[..la],
            right: &right[..rb],
        })
    }

    /// 从后端取走一组（不比较，除必要的查找外）。
    fn take_back(&mut self) -> Option<Group<'a, T>> {
        if self.exhausted() {
            return None;
        }
        let (la, rb) = self.back_lens();
        let left = self.left;
        let right = self.right;
        self.left = &left[..left.len() - la];
        self.right = &right[..right.len() - rb];
        self.back = None;
        self.invalidate_front();
        Some(Group {
            left: &left[left.len() - la..],
            right: &right[right.len() - rb..],
        })
    }

    /// 从前端消费后，若后端缓存已经被吃掉则丢弃；否则它仍是有效的后缀组。
    #[inline]
    fn invalidate_back(&mut self) {
        if let Some((la, rb)) = self.back {
            if la > self.left.len() || rb > self.right.len() {
                self.back = None;
            }
        }
    }

    /// 从后端消费后，若前端缓存已经被吃掉则丢弃；否则它仍是有效的前缀组。
    #[inline]
    fn invalidate_front(&mut self) {
        if let Some((la, rb)) = self.front {
            if la > self.left.len() || rb > self.right.len() {
                self.front = None;
            }
        }
    }

    /// 查看剩余内容中最小键的分组，不消费、不改变 `size_hint`。
    ///
    /// 同端成功预览后再次预览或取走零比较；另一端取走不同键不会使该预览失效；
    /// 若剩下的恰好是一组且已被任意一端预览过，从任一端预览都零比较。
    pub fn peek_front(&mut self) -> Option<Group<'a, T>> {
        if self.exhausted() {
            return None;
        }
        let (la, rb) = self.front_lens();
        let left = self.left;
        let right = self.right;
        Some(Group {
            left: &left[..la],
            right: &right[..rb],
        })
    }

    /// 查看剩余内容中最大键的分组，不消费、不改变 `size_hint`。
    ///
    /// 语义与 [`Groups::peek_front`] 对称。
    pub fn peek_back(&mut self) -> Option<Group<'a, T>> {
        if self.exhausted() {
            return None;
        }
        let (la, rb) = self.back_lens();
        let left = self.left;
        let right = self.right;
        Some(Group {
            left: &left[left.len() - la..],
            right: &right[right.len() - rb..],
        })
    }
}

impl<'a, T, F> Iterator for Groups<'a, T, F>
where
    F: FnMut(&T, &T) -> Ordering,
{
    type Item = Group<'a, T>;

    #[inline]
    fn next(&mut self) -> Option<Group<'a, T>> {
        self.take_front()
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let lower = if self.exhausted() { 0 } else { 1 };
        let upper = self.left.len().checked_add(self.right.len());
        (lower, upper)
    }
}

impl<'a, T, F> DoubleEndedIterator for Groups<'a, T, F>
where
    F: FnMut(&T, &T) -> Ordering,
{
    #[inline]
    fn next_back(&mut self) -> Option<Group<'a, T>> {
        self.take_back()
    }
}

impl<'a, T, F> FusedIterator for Groups<'a, T, F> where F: FnMut(&T, &T) -> Ordering {}
