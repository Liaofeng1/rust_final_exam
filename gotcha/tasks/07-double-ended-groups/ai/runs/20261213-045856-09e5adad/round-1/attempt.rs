use std::cmp::Ordering;
use std::fmt;
use std::iter::FusedIterator;

/// A key group: the maximal runs of one key taken from the two input slices.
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

impl<'a, T: fmt::Debug> fmt::Debug for Group<'a, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Group")
            .field("left", &self.left)
            .field("right", &self.right)
            .finish()
    }
}

impl<'a, T: PartialEq> PartialEq for Group<'a, T> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.left == other.left && self.right == other.right
    }
}

impl<'a, T: Eq> Eq for Group<'a, T> {}

/// Absolute index ranges of a single group inside the two input slices.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Ranges {
    l0: usize,
    l1: usize,
    r0: usize,
    r1: usize,
}

impl Ranges {
    /// True when these ranges cover every element that is still unconsumed.
    #[inline]
    fn covers_all(self, l_lo: usize, l_hi: usize, r_lo: usize, r_hi: usize) -> bool {
        self.l0 == l_lo && self.l1 == l_hi && self.r0 == r_lo && self.r1 == r_hi
    }
}

pub struct Groups<'a, T, F> {
    left: &'a [T],
    right: &'a [T],
    l_lo: usize,
    l_hi: usize,
    r_lo: usize,
    r_hi: usize,
    front: Option<Ranges>,
    back: Option<Ranges>,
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

/// Logical position `i` of a run search; `i` is counted from `lo` when scanning
/// forwards and from `hi - 1` when scanning backwards.
#[inline]
fn logical_index(lo: usize, hi: usize, reverse: bool, i: usize) -> usize {
    if reverse {
        hi - 1 - i
    } else {
        lo + i
    }
}

/// Length of the maximal run of elements comparing `Equal` to the key element,
/// which sits at `lo` (forwards) or `hi - 1` (backwards) inside `lo..hi`.
///
/// Galloping followed by binary search: at most `2 * bits(len)` comparator
/// calls for a run of `len` elements, no matter how large the surrounding
/// slices are.  All index arithmetic is overflow free.
fn run_len<T, F>(compare: &mut F, slice: &[T], lo: usize, hi: usize, reverse: bool) -> usize
where
    F: FnMut(&T, &T) -> Ordering,
{
    debug_assert!(lo < hi);
    let n = hi - lo;
    let key = &slice[logical_index(lo, hi, reverse, 0)];

    // Invariant: run length lies in (lower, upper].
    let mut lower = 0usize;
    let mut upper = n;
    let mut step = 1usize;

    // Gallop: grow the bracket exponentially.
    loop {
        if step >= n {
            upper = n;
            break;
        }
        let p = logical_index(lo, hi, reverse, step);
        if compare(key, &slice[p]) == Ordering::Equal {
            lower = step;
            if step > n / 2 {
                // Doubling would step out of range; the rest is binary searched.
                upper = n;
                break;
            }
            step *= 2;
        } else {
            upper = step;
            break;
        }
    }

    // Binary search inside the bracket.
    while upper - lower > 1 {
        let mid = lower + (upper - lower) / 2;
        let p = logical_index(lo, hi, reverse, mid);
        if compare(key, &slice[p]) == Ordering::Equal {
            lower = mid;
        } else {
            upper = mid;
        }
    }
    lower + 1
}

/// Group with the smallest key among `left[l_lo..l_hi]` / `right[r_lo..r_hi]`.
fn front_group<T, F>(
    compare: &mut F,
    left: &[T],
    l_lo: usize,
    l_hi: usize,
    right: &[T],
    r_lo: usize,
    r_hi: usize,
) -> Ranges
where
    F: FnMut(&T, &T) -> Ordering,
{
    if l_lo == l_hi {
        let b = run_len(compare, right, r_lo, r_hi, false);
        Ranges { l0: l_lo, l1: l_lo, r0: r_lo, r1: r_lo + b }
    } else if r_lo == r_hi {
        let a = run_len(compare, left, l_lo, l_hi, false);
        Ranges { l0: l_lo, l1: l_lo + a, r0: r_lo, r1: r_lo }
    } else {
        match compare(&left[l_lo], &right[r_lo]) {
            Ordering::Equal => {
                let a = run_len(compare, left, l_lo, l_hi, false);
                let b = run_len(compare, right, r_lo, r_hi, false);
                Ranges { l0: l_lo, l1: l_lo + a, r0: r_lo, r1: r_lo + b }
            }
            Ordering::Less => {
                let a = run_len(compare, left, l_lo, l_hi, false);
                Ranges { l0: l_lo, l1: l_lo + a, r0: r_lo, r1: r_lo }
            }
            Ordering::Greater => {
                let b = run_len(compare, right, r_lo, r_hi, false);
                Ranges { l0: l_lo, l1: l_lo, r0: r_lo, r1: r_lo + b }
            }
        }
    }
}

/// Group with the largest key among `left[l_lo..l_hi]` / `right[r_lo..r_hi]`.
fn back_group<T, F>(
    compare: &mut F,
    left: &[T],
    l_lo: usize,
    l_hi: usize,
    right: &[T],
    r_lo: usize,
    r_hi: usize,
) -> Ranges
where
    F: FnMut(&T, &T) -> Ordering,
{
    if l_lo == l_hi {
        let b = run_len(compare, right, r_lo, r_hi, true);
        Ranges { l0: l_hi, l1: l_hi, r0: r_hi - b, r1: r_hi }
    } else if r_lo == r_hi {
        let a = run_len(compare, left, l_lo, l_hi, true);
        Ranges { l0: l_hi - a, l1: l_hi, r0: r_hi, r1: r_hi }
    } else {
        match compare(&left[l_hi - 1], &right[r_hi - 1]) {
            Ordering::Equal => {
                let a = run_len(compare, left, l_lo, l_hi, true);
                let b = run_len(compare, right, r_lo, r_hi, true);
                Ranges { l0: l_hi - a, l1: l_hi, r0: r_hi - b, r1: r_hi }
            }
            Ordering::Less => {
                let b = run_len(compare, right, r_lo, r_hi, true);
                Ranges { l0: l_hi, l1: l_hi, r0: r_hi - b, r1: r_hi }
            }
            Ordering::Greater => {
                let a = run_len(compare, left, l_lo, l_hi, true);
                Ranges { l0: l_hi - a, l1: l_hi, r0: r_hi, r1: r_hi }
            }
        }
    }
}

impl<'a, T, F> Groups<'a, T, F>
where
    F: FnMut(&T, &T) -> Ordering,
{
    #[inline]
    fn is_empty(&self) -> bool {
        self.l_lo == self.l_hi && self.r_lo == self.r_hi
    }

    #[inline]
    fn make(&self, g: Ranges) -> Group<'a, T> {
        let left: &'a [T] = self.left;
        let right: &'a [T] = self.right;
        Group {
            left: &left[g.l0..g.l1],
            right: &right[g.r0..g.r1],
        }
    }

    /// Locates the front group; leaves `self` untouched, so a panicking
    /// comparator consumes nothing.
    fn compute_front(&mut self) -> Ranges {
        let left: &'a [T] = self.left;
        let right: &'a [T] = self.right;
        let (l_lo, l_hi) = (self.l_lo, self.l_hi);
        let (r_lo, r_hi) = (self.r_lo, self.r_hi);
        front_group(&mut self.compare, left, l_lo, l_hi, right, r_lo, r_hi)
    }

    /// Locates the back group; leaves `self` untouched.
    fn compute_back(&mut self) -> Ranges {
        let left: &'a [T] = self.left;
        let right: &'a [T] = self.right;
        let (l_lo, l_hi) = (self.l_lo, self.l_hi);
        let (r_lo, r_hi) = (self.r_lo, self.r_hi);
        back_group(&mut self.compare, left, l_lo, l_hi, right, r_lo, r_hi)
    }

    fn take_front(&mut self, g: Ranges) {
        self.l_lo = g.l1;
        self.r_lo = g.r1;
        self.front = None;
        if self.back == Some(g) {
            self.back = None;
        }
    }

    fn take_back(&mut self, g: Ranges) {
        self.l_hi = g.l0;
        self.r_hi = g.r0;
        self.back = None;
        if self.front == Some(g) {
            self.front = None;
        }
    }

    /// Peek at the group with the smallest remaining key without consuming it.
    pub fn peek_front(&mut self) -> Option<Group<'a, T>> {
        if self.is_empty() {
            self.front = None;
            self.back = None;
            return None;
        }
        let cached_front = self.front;
        let cached_back = self.back;
        let g = match cached_front {
            Some(g) => g,
            None => {
                let g = match cached_back {
                    Some(bg) if bg.covers_all(self.l_lo, self.l_hi, self.r_lo, self.r_hi) => bg,
                    _ => self.compute_front(),
                };
                self.front = Some(g);
                g
            }
        };
        Some(self.make(g))
    }

    /// Peek at the group with the largest remaining key without consuming it.
    pub fn peek_back(&mut self) -> Option<Group<'a, T>> {
        if self.is_empty() {
            self.front = None;
            self.back = None;
            return None;
        }
        let cached_back = self.back;
        let cached_front = self.front;
        let g = match cached_back {
            Some(g) => g,
            None => {
                let g = match cached_front {
                    Some(fg) if fg.covers_all(self.l_lo, self.l_hi, self.r_lo, self.r_hi) => fg,
                    _ => self.compute_back(),
                };
                self.back = Some(g);
                g
            }
        };
        Some(self.make(g))
    }
}

impl<'a, T, F> Iterator for Groups<'a, T, F>
where
    F: FnMut(&T, &T) -> Ordering,
{
    type Item = Group<'a, T>;

    fn next(&mut self) -> Option<Group<'a, T>> {
        if self.is_empty() {
            self.front = None;
            self.back = None;
            return None;
        }
        let cached_front = self.front;
        let cached_back = self.back;
        let g = match cached_front {
            Some(g) => g,
            None => match cached_back {
                Some(bg) if bg.covers_all(self.l_lo, self.l_hi, self.r_lo, self.r_hi) => bg,
                _ => self.compute_front(),
            },
        };
        self.take_front(g);
        Some(self.make(g))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let ln = self.l_hi - self.l_lo;
        let rn = self.r_hi - self.r_lo;
        let lower = if ln != 0 || rn != 0 { 1 } else { 0 };
        (lower, ln.checked_add(rn))
    }
}

impl<'a, T, F> DoubleEndedIterator for Groups<'a, T, F>
where
    F: FnMut(&T, &T) -> Ordering,
{
    fn next_back(&mut self) -> Option<Group<'a, T>> {
        if self.is_empty() {
            self.front = None;
            self.back = None;
            return None;
        }
        let cached_back = self.back;
        let cached_front = self.front;
        let g = match cached_back {
            Some(g) => g,
            None => match cached_front {
                Some(fg) if fg.covers_all(self.l_lo, self.l_hi, self.r_lo, self.r_hi) => fg,
                _ => self.compute_back(),
            },
        };
        self.take_back(g);
        Some(self.make(g))
    }
}

impl<'a, T, F> FusedIterator for Groups<'a, T, F> where F: FnMut(&T, &T) -> Ordering {}

impl<'a, T, F> fmt::Debug for Groups<'a, T, F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Groups")
            .field("left_remaining", &(self.l_hi - self.l_lo))
            .field("right_remaining", &(self.r_hi - self.r_lo))
            .finish()
    }
}
