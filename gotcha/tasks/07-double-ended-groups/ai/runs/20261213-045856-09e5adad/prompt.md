# 双端归并同键组

给两个已排序的切片，按比较器定义的同键关系进行归并。每次返回某个键在两个切片里的连续分组，调用者可以混着从前后取。

```rust
use std::cmp::Ordering;

pub struct Group<'a, T> {
    pub left: &'a [T],
    pub right: &'a [T],
}

pub struct Groups<'a, T, F> { /* 私有字段 */ }

pub fn merge_groups<'a, T, F>(left: &'a [T], right: &'a [T], compare: F) -> Groups<'a, T, F>
where F: FnMut(&T, &T) -> Ordering;
```

- `Groups` 实现 `Iterator<Item = Group<'a, T>>`、`DoubleEndedIterator` 和 `FusedIterator`。比较器给出一致的全预序，同键元素比较为 `Equal`，两个输入都按此顺序非递减。
- `next()` 取剩余内容中最小键，`next_back()` 取最大键。返回这一键在两边的全部元素。某边没有这一键就返回空切片。同一个键只能被取走一次，包括交替从前后取的场景。
- 非空返回切片直接借用原输入中的连续区域，保留原位置和顺序。不能分配堆内存，不能克隆元素或回调。完整消费的总比较次数应与两边元素总数呈线性关系。
- `size_hint()` 的下界在还剩元素时为 1，耗尽时为 0。上界是两边尚未取走的元素数之和，如果这个和不可用 `usize` 表示，返回 `None`。
- 用 stable Rust 标准库和 safe Rust。

例子：左边 `[1, 1, 4]`，右边 `[1, 3, 4, 4]`。先 `next_back` 得到 `([4], [4, 4])`，再 `next` 得到 `([1, 1], [1])`，最后得到 `([], [3])`。

## 双端预览

为 `Groups<'a, T, F>` 增加 `pub fn peek_front(&mut self) -> Option<Group<'a, T>>` 和 `pub fn peek_back(&mut self) -> Option<Group<'a, T>>`。预览不消费，不改变 size_hint，返回切片仍可在继续使用迭代器后访问。构造时不调用比较器，首次请求某个分组时才查找。

比较器可能很贵。同端成功预览过且尚未消费的组，再次从该端预览或取走时须零比较。从另一端取走不同键不能使已预览组失效。如果剩下的所有元素恰好是一组、且该组已经在任意一端成功预览过，则从任意一端预览或消费都须零比较。耗尽后两个预览均为 None，也不调用比较器。比较器 panic 时不消费任何输入，已成功预览的组仍可使用。

## 按输出组长限制比较次数

比较器可能从外部读取键，每次调用都有成本。对于一次成功的 next、next_back 或预览，设所得组在两侧的长度为 a、b。除更严格的缓存零比较规则外，这次调用最多可作 `7 + 2 × (bits(a) + bits(b))` 次比较。bits(0)=0，其余 bits(x) 为 x 的二进制位数。预算仅取决于本组的长度，和后续尚未消费的元素数无关。所有合法切片都适用，包括长度接近 usize::MAX 的零大小类型切片；长度相加和索引计算不能溢出或 panic。
