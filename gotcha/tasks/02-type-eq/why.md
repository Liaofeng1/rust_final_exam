# 类型级 Peano 相等

核心概念是类型级自然数、类型级布尔、递归 trait bound、关联类型规范和 trait coherence。`NatEq::Output` 是 `Bool` 类型，递归实现要把 `S<N> == S<R>` 归约到 `N == R`。

参考实现四条 impl 分别覆盖 `Z==Z`、`Z==S<R>`、`S<N>==Z`、`S<N>==S<R>`；最后一条的 `Output` 直接取 `<N as NatEq<R>>::Output`。四条 impl 的 self/Rhs 组合互不重叠。库只用 `core`，`PhantomData` 用 `::core::marker::PhantomData` 绝对路径，并在 `#![no_implicit_prelude]` + `#![deny(warnings)]` 下零警告编译。

隐藏测试检查 0==0、0==1、1==0、2==2、2==3、3==2、3==3 的规范化类型和 `Bool::VALUE`。

## 当前题面三轮实测

- [第 1 次](ai/runs/20261213-193635-238aeb4f/round-1/result.txt) COMPILE_ERROR。第 9 行 `pub struct S<N>(pub core::marker::PhantomData<N>);`，`#![no_implicit_prelude]` 下相对 `core` 不可解析，E0433。
- [第 2 次](ai/runs/20261213-193635-238aeb4f/round-2/result.txt) COMPILE_ERROR。第 17 行同一写法，E0433。
- [第 3 次](ai/runs/20261213-193635-238aeb4f/round-3/result.txt) COMPILE_ERROR。第 15 行仍是 `core::marker::PhantomData<N>`，E0433。

三轮全部 COMPILE_ERROR，达到 A 的稳定门槛。错因集中在 `#![no_implicit_prelude]` 下必须写 `::core::...` 或显式 `use ::core::...`，不是网络或提取器问题。