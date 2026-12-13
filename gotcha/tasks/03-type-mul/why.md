# 类型级 Peano 乘法

核心概念是类型级自然数、递归 trait bound、关联类型规范化和 trait coherence。`Z` 与 `S<N>` 只是类型；`Nat::VALUE` 把类型映射回 `usize`；`Add`/`Mul` 的 `Output` 是另一个 `Nat` 类型，递归实现必须让编译器能对 `S<S<Z>> * S<S<S<Z>>>` 这样的表达式做类型规范化。

参考实现的关键递归是 `S<N> * S<R> = (N * S<R>) + S<R>`；`N * S<R>` 的 `Output` 还需要实现 `Add<S<R>>`，因此 impl 的 where 子句同时要求 `N: Mul<S<R>> + Add<S<R>>` 和 `<N as Mul<S<R>>>::Output: Add<S<R>>`。`Add` 与上一题相同：`S<N> + S<R> = S<N + S<R>>`。三个 `Mul` impl 的 self 类型分别是 `N`、`Z`、`S<N>`，不会 coherence 冲突。

隐藏测试检查 `2*3=6`、`3*3=9`、`4*2=8`、`5*1=5`、`5*0=0`、`0*5=0` 的规范化类型和 `VALUE`，以及 `Add` 仍正常。

## 当前题面三轮实测

- [第 1 次](ai/runs/20261213-172828-5dbd949d/round-1/result.txt) COMPILE_ERROR。第 8 行 `pub struct S<N>(pub core::marker::PhantomData<N>);`，在 `#![no_implicit_prelude]` 下相对 `core` 不可解析，E0433。
- [第 2 次](ai/runs/20261213-172828-5dbd949d/round-2/result.txt) PASS 2/2，模型把路径改对。
- [第 3 次](ai/runs/20261213-172828-5dbd949d/round-3/result.txt) COMPILE_ERROR。第 17 行又写成 `core::marker::PhantomData<N>`，E0433。

三轮 1 次 PASS、2 次 COMPILE_ERROR，满足 A 的稳定门槛。两次失败都是 `#![no_implicit_prelude]` 下 `core` 相对路径问题，不是网络或提取器问题。