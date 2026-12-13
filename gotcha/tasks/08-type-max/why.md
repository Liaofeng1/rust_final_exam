# 类型级 Peano 最大值

核心概念是类型级自然数、递归 trait bound、关联类型规范和 trait coherence。`Max::Output` 是另一个 `Nat` 类型，递归实现要把 `S<N> max S<R>` 归约到 `N max R`。

参考实现三条 impl：`Z max R = R`（self 为 Z）、`S<N> max Z = S<N>`（Rhs 为 Z）、`S<N> max S<R> = S<N max R>`（self/Rhs 都是 S）。三条的 self/Rhs 组合互不重叠。库只用 `core`，`PhantomData` 用 `::core::marker::PhantomData` 绝对路径，并在 `#![no_implicit_prelude]` + `#![deny(warnings)]` 下零警告编译。

隐藏测试检查 0 max 0、0 max 2、2 max 0、3 max 2、2 max 3、3 max 3、4 max 2 的规范化类型和 `Nat::VALUE`。

## 当前题面三轮实测

- [第 1 次](ai/runs/20261213-213606-f68b77d2/round-1/result.txt) COMPILE_ERROR。第 6 行 `use core::marker::PhantomData;`，`#![no_implicit_prelude]` 下相对 `core` 不可解析，E0433。
- [第 2 次](ai/runs/20261213-213606-f68b77d2/round-2/result.txt) COMPILE_ERROR。第 11 行同一写法，E0433。
- [第 3 次](ai/runs/20261213-213606-f68b77d2/round-3/result.txt) PASS 3/3，模型把路径改对。

三轮 1 次 PASS、2 次 COMPILE_ERROR，满足 A 的稳定门槛。两次失败都是 `#![no_implicit_prelude]` 下 `core` 相对路径问题，不是网络或提取器问题。
