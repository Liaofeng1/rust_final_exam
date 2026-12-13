# 借贷式可变窗口迭代器

实现一个 stable Rust 库：

```rust
pub trait LendingIterator {
    type Item<'a>
    where
        Self: 'a;

    fn next(&mut self) -> Option<Self::Item<'_>>;
}

pub struct WindowsMut<'a, T> { /* 字段自定 */ }

impl<'a, T> WindowsMut<'a, T> {
    pub fn new(data: &'a mut [T], width: usize) -> Self;
    pub fn next_back(&mut self) -> Option<&mut [T]>;
    pub fn len(&self) -> usize;
    pub fn is_empty(&self) -> bool;
    pub fn split_at(self, at: usize) -> (Self, Self);
}

impl<'a, T> LendingIterator for WindowsMut<'a, T> {
    type Item<'b>
        = &'b mut [T]
    where
        Self: 'b;
}
```

`WindowsMut` 把输入按固定宽度切成互不重叠的窗口。`width == 0` 或 `width > data.len()` 时没有窗口：`len()` 为 0，`next` 和 `next_back` 都返回 `None`。否则令 `k = data.len() / width`，窗口依次是 `data[0..width]`、`data[width..2*width]`、…、`data[(k-1)*width..k*width]`；末尾不足 `width` 的元素不产出，也不被移动或修改。

`next` 产出最左边尚未产出的窗口，`next_back` 产出最右边尚未产出的窗口；每个窗口恰好产出一次，两端拿到的窗口互不重叠。`len` 是剩余窗口数，`is_empty` 等价于 `len == 0`。耗尽后两者都返回 `None` 且 `len` 为 0。

`split_at(at)` 要求 `at <= len()`，把尚未产出的窗口按顺序分成两半：左半是前 `at` 个窗口，右半是其余窗口；两半宽度相同、各自的 `len` 正确，仍可独立调用 `next`/`next_back`，返回的切片都直接指向原数据且互不重叠。`split_at` 自身不申请堆内存；`at > len()` 时 panic。

返回的切片直接指向原数据，调用者可以修改；在窗口存活期间不能再次借用迭代器（由 `Item<'_>` 的借贷签名保证）。构造、`next`、`next_back` 都不申请堆内存，不使用 unsafe，不增加 `T: Clone`、`T: 'static` 等约束。**库 crate 必须标注 `#![no_std]`、`#![no_implicit_prelude]` 和 `#![deny(warnings)]`**：只使用 `core`，不得使用 `std` 或 `alloc`；不得依赖标准 prelude，`Option`、`Some`、`None` 等名字必须显式 `use` 或用绝对路径；库必须在零警告下编译。

例：`data = [0,1,2,3,4,5]`、`width = 2` 时，`next` 得到 `[0,1]`，`next_back` 得到 `[4,5]`，再 `next` 得到 `[2,3]`，之后耗尽；`data = [0,1,2,3,4]`、`width = 2` 时只产出 `[0,1]` 和 `[2,3]`，末尾的 `4` 不产出。
