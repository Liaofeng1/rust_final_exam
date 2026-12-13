# 类型级 Peano 比较

核心概念是类型级自然数、类型级布尔、递归 trait bound、关联类型规范和 trait coherence。`Z`/`S<N>` 是数，`True`/`False` 是结果；`Lt::Output` 必须是 `Bool` 类型，递归实现要让编译器能对 `S<S<Z>> < S<S<S<Z>>>` 做类型规范化。

参考实现的四个 impl 分别覆盖 `Z<Z`、`Z<S<R>`、`S<N><Z`、`S<N><S<R>`；最后一条把问题归约到 `N < R`，`Output` 直接取 `<N as Lt<R>>::Output`。四条 impl 的 self/Rhs 组合互不重叠。库只用 `core`，`PhantomData` 用 `::core::marker::PhantomData` 绝对路径，并在 `#![no_implicit_prelude]` + `#![deny(warnings)]` 下零警告编译。

隐藏测试检查 0<0/0<1/1<0、2<3/3<2/3<3/4<2 的规范化类型和 `Bool::VALUE`。

## 当前题面三轮实测

- [第 1 次](ai/runs/20261213-184854-b213a6f3/round-1/result.txt) COMPILE_ERROR。第 10 行写 `use core::marker::PhantomData;`；`#![no_implicit_prelude]` 下相对路径 `core` 不在作用域，E0433。
- [第 2 次](ai/runs/20261213-184854-b213a6f3/round-2/result.txt) COMPILE_ERROR。第 17 行 `pub struct S<N>(pub core::marker::PhantomData<N>);`，同一错误：应写 `::core::marker::PhantomData` 或显式 `use`。
- [第 3 次](ai/runs/20261213-184854-b213a6f3/round-3/result.txt) PASS 3/3，模型改用可解析的路径。

三轮 1 次 PASS、2 次 COMPILE_ERROR，满足 A 的稳定门槛。错因集中在 `#![no_implicit_prelude]` 下 `core` 必须写绝对路径或显式 `use`，不是网络或提取器问题。