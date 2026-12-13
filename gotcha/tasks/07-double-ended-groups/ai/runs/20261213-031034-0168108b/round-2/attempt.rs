use std::cmp::Ordering;
use std::fmt;
use std::iter::FusedIterator;

pub struct Group<'a, T> {
    pub left: &'a [T],
    pub right: &'a [T],
}

impl<'a, T> Copy for Group<'a, T> {}

impl<'a, T> Clone for Group<'a, T> {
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

pub struct Groups<'a, T, F> {
    left: &'a [T],
    right: &'a [T],
    compare: F,
    front: Option<(usize, usize)>,
    back: Option<(usize, usize)>,
}

fn run_front<T, F>(s: &[T], compare: &mut F) -> usize
where
    F: FnMut(&T, &T) -> Ordering,
{
    let n = s.len();
    if n == 0 {
        return 0;
    }
    let head = &s[0];
    let mut k = 1;
    while k < n {
        if compare(&s[k], head) != Ordering::Equal {
            break;
        }
        k += 1;
    }
    k
}

fn run_back<T, F>(s: &[T], compare: &mut F) -> usize
where
    F: FnMut(&T, &T) -> Ordering,
{
    let n = s.len();
    if n == 0 {
        return 0;
    }
    let tail = &s[n - 1];
    let mut k = 1;
    while k < n {
        if compare(&s[n - 1 - k], tail) != Ordering::Equal {
            break;
        }
        k += 1;
    }
    k
}

impl<'a, T, F> Groups<'a, T, F>
where
    F: FnMut(&T, &T) -> Ordering,
{
    fn compute_front(&mut self) -> Option<(usize, usize)> {
        if let Some(p) = self.front {
            return Some(p);
        }
        if let Some((c, d)) = self.back {
            if c == self.left.len() && d == self.right.len() {
                self.front = Some((c, d));
                return Some((c, d));
            }
        }
        let l = self.left;
        let r = self.right;
        let counts = if l.is_empty() {
            if r.is_empty() {
                None
            } else {
                Some((0, run_front(r, &mut self.compare)))
            }
        } else if r.is_empty() {
            Some((run_front(l, &mut self.compare), 0))
        } else {
            match (self.compare)(&l[0], &r[0]) {
                Ordering::Less => Some((run_front(l, &mut self.compare), 0)),
                Ordering::Greater => Some((0, run_front(r, &mut self.compare))),
                Ordering::Equal => Some((
                    run_front(l, &mut self.compare),
                    run_front(r, &mut self.compare),
                )),
            }
        };
        self.front = counts;
        counts
    }

    fn compute_back(&mut self) -> Option<(usize, usize)> {
        if let Some(p) = self.back {
            return Some(p);
        }
        if let Some((a, b)) = self.front {
            if a == self.left.len() && b == self.right.len() {
                self.back = Some((a, b));
                return Some((a, b));
            }
        }
        let l = self.left;
        let r = self.right;
        let counts = if l.is_empty() {
            if r.is_empty() {
                None
            } else {
                Some((0, run_back(r, &mut self.compare)))
            }
        } else if r.is_empty() {
            Some((run_back(l, &mut self.compare), 0))
        } else {
            match (self.compare)(&l[l.len() - 1], &r[r.len() - 1]) {
                Ordering::Greater => Some((run_back(l, &mut self.compare), 0)),
                Ordering::Less => Some((0, run_back(r, &mut self.compare))),
                Ordering::Equal => Some((
                    run_back(l, &mut self.compare),
                    run_back(r, &mut self.compare),
                )),
            }
        };
        self.back = counts;
        counts
    }

    fn take_front(&mut self) -> Option<Group<'a, T>> {
        let (a, b) = self.compute_front()?;
        let l = self.left;
        let r = self.right;
        self.front = None;
        self.left = &l[a..];
        self.right = &r[b..];
        if let Some((c, d)) = self.back {
            if c > self.left.len() || d > self.right.len() {
                self.back = None;
            }
        }
        Some(Group {
            left: &l[..a],
            right: &r[..b],
        })
    }

    fn take_back(&mut self) -> Option<Group<'a, T>> {
        let (c, d) = self.compute_back()?;
        let l = self.left;
        let r = self.right;
        self.back = None;
        let (ll, rl) = (l.len(), r.len());
        self.left = &l[..ll - c];
        self.right = &r[..rl - d];
        if let Some((a, b)) = self.front {
            if a > self.left.len() || b > self.right.len() {
                self.front = None;
            }
        }
        Some(Group {
            left: &l[ll - c..],
            right: &r[rl - d..],
        })
    }

    pub fn peek_front(&mut self) -> Option<Group<'a, T>> {
        let (a, b) = self.compute_front()?;
        let l = self.left;
        let r = self.right;
        Some(Group {
            left: &l[..a],
            right: &r[..b],
        })
    }

    pub fn peek_back(&mut self) -> Option<Group<'a, T>> {
        let (c, d) = self.compute_back()?;
        let l = self.left;
        let r = self.right;
        Some(Group {
            left: &l[l.len() - c..],
            right: &r[r.len() - d..],
        })
    }
}

impl<'a, T, F> Iterator for Groups<'a, T, F>
where
    F: FnMut(&T, &T) -> Ordering,
{
    type Item = Group<'a, T>;

    fn next(&mut self) -> Option<Self::Item> {
        self.take_front()
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let lower = if self.left.is_empty() && self.right.is_empty() {
            0
        } else {
            1
        };
        (lower, self.left.len().checked_add(self.right.len()))
    }
}

impl<'a, T, F> DoubleEndedIterator for Groups<'a, T, F>
where
    F: FnMut(&T, &T) -> Ordering,
{
    fn next_back(&mut self) -> Option<Self::Item> {
        self.take_back()
    }
}

impl<'a, T, F> FusedIterator for Groups<'a, T, F> where F: FnMut(&T, &T) -> Ordering {}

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
