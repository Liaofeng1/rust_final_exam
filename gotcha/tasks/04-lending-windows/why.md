# 借贷式可变窗口迭代器

核心概念是 GAT（generic associated type）、借贷迭代器、`no_std`/`no_implicit_prelude`，以及把剩余窗口一分为二的借用拆分：`Item<'a>` 的生命周期绑定到 `&mut self`，所以一个窗口存活时不能再推进迭代器；`split_at` 则要把同一段剩余切片按窗口边界拆成两个独立迭代器。

参考实现只保存一段剩余切片、窗口宽度和剩余窗口数。`new` 先按 `floor(len / width)` 截掉末尾不足一窗的部分，`next` 从剩余切片头部 `split_at_mut(width)`，`next_back` 从尾部切出最后 `width` 个元素；两者都通过 `Option::take` 把剩余切片的所有权临时移出，再把新的剩余部分放回。`split_at` 在 `at * width` 处一次 `split_at_mut`，再把左右两段分别装进两个迭代器，因此不需要 unsafe，也不申请堆内存。全部代码只用 `core`，crate 标注 `#![no_std]`、`#![no_implicit_prelude]` 和 `#![deny(warnings)]`，`Option`/`Some`/`None` 通过显式 `use ::core::option::...` 引入。

隐藏测试检查前后端交错消费、奇偶剩余、宽度为 0 或大于长度、空输入、零大小类型、无 Clone 约束、trait 泛型调用、`split_at` 的边界/切分/消费后再切/不分配，以及整条路径的分配计数。上一版并发批处理、`std` GAT 版本、`no_std` GAT 版本和加 `split_at` 的版本都被 MiMo 连续做对两次；当前版本保留 `split_at`，同时要求 `no_implicit_prelude` 和 `deny(warnings)`。

## 当前题面三轮实测

- [第 1 次](ai/runs/20261213-172847-7a699688/round-1/result.txt) COMPILE_ERROR。第 5 行 `use core::option::{None, Option, Some};`，`#![no_implicit_prelude]` 下相对 `core` 不可解析，E0433；第 65 行 `core::panic!` 同样。
- [第 2 次](ai/runs/20261213-172847-7a699688/round-2/result.txt) COMPILE_ERROR。第 12 行 `core::option::Option` 与第 70 行 `core::panic!`，同一类 E0433。
- [第 3 次](ai/runs/20261213-172847-7a699688/round-3/result.txt) COMPILE_ERROR。第 5、6 行再次使用 `use core::option::Option` / `use core::option::Option::{None, Some};`，E0433。

三轮全部 COMPILE_ERROR，达到 A 的稳定门槛。错因集中在 `#![no_implicit_prelude]` 下必须写 `::core::...` 或显式 `use ::core::...`，不是网络或提取器问题。