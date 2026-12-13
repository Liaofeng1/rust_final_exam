```rust
#![no_std]
#![no_implicit_prelude]
#![deny(warnings)]

// 借贷式（lending）迭代器：`Item` 可以借用迭代器自身持有的数据，
// 因此在某个窗口存活期间无法再次借用迭代器。
pub trait LendingIterator {
    type Item<'a>
    where
        Self: 'a;

    fn next(&mut self) -> core::option::Option<Self::Item<'_>>;
}

// 把 `data` 按固定宽度 `width` 切成互不重叠的可变窗口。
//
// 不变式：
//   * `width == 0` 时 `remaining == 0`（不产出窗口，也不会除零）；
//   * `front + remaining * width <= data.len()`；
//   * 末尾不足 `width` 的元素留在 `data` 中，永不产出、永不移动。
//
// 字段不申请任何堆内存，所有返回的切片都是原数据的子切片。
pub struct WindowsMut<'a, T> {
    // 原始切片（或 `split_at` 切出的子切片）
    data: &'a mut [T],
    // 窗口宽度，构造之后不再变化
    width: usize,
    // 下一个正向窗口在 `data` 中的起始下标（以元素计）
    front: usize,
    // 尚未产出的窗口个数
    remaining: usize,
}

impl<'a, T> WindowsMut<'a, T> {
    pub fn new(data: &'a mut [T], width: usize) -> Self {
        // width == 0 或 width > data.len() 时没有任何窗口
        let remaining = if width == 0 { 0 } else { data.len() / width };
        WindowsMut {
            data: data,
            width: width,
            front: 0,
            remaining: remaining,
        }
    }

    // 产出最右边尚未产出的窗口。
    pub fn next_back(&mut self) -> core::option::Option<&mut [T]> {
        if self.remaining == 0 {
            return core::option::Option::None;
        }
        self.remaining -= 1;
        let width = self.width;
        let end = self.front + self.remaining * width;
        core::option::Option::Some(&mut self.data[end..end + width])
    }

    // 剩余窗口数
    pub fn len(&self) -> usize {
        self.remaining
    }

    pub fn is_empty(&self) -> bool {
        self.remaining == 0
    }

    // 把尚未产出的窗口按顺序分成两半：左半为前 `at` 个窗口，右半为其余。
    // 不申请堆内存，两半宽度相同且互不重叠；`at > len()` 时 panic。
    pub fn split_at(self, at: usize) -> (Self, Self) {
        if at > self.remaining {
            core::panic!(
                "WindowsMut::split_at: `at` exceeds the number of remaining windows"
            );
        }
        let WindowsMut { data, width, front, remaining } = self;
        // 左半覆盖 [0, mid)，右半覆盖 [mid, len)，尾部残留元素归右半
        let mid = front + at * width;
        let (left, right) = data.split_at_mut(mid);
        (
            WindowsMut {
                data: left,
                width: width,
                front: front,
                remaining: at,
            },
            WindowsMut {
                data: right,
                width: width,
                front: 0,
                remaining: remaining - at,
            },
        )
    }
}

impl<'a, T> LendingIterator for WindowsMut<'a, T> {
    type Item<'b> = &'b mut [T]
    where
        Self: 'b;

    // 产出最左边尚未产出的窗口。
    fn next(&mut self) -> core::option::Option<Self::Item<'_>> {
        if self.remaining == 0 {
            return core::option::Option::None;
        }
        let width = self.width;
        let start = self.front;
        self.front += width;
        self.remaining -= 1;
        core::option::Option::Some(&mut self.data[start..start + width])
    }
}
```