# 类型级 Peano 加法

核心概念是类型级自然数、递归 trait bound、关联类型规范和 trait coherence。`Z` 与 `S<N>` 只是类型；`Nat::VALUE` 把类型映射回 `usize`；`Add` 的 `Output` 是另一个 `Nat` 类型，递归实现必须让编译器能对 `S<S<Z>> + S<Z>` 这样的表达式做类型规范化。

参考实现的关键递归是 `S<N> + S<R> = S<N + S<R>>`，而不是 `S<N + R>`：后者在 `N = Z` 时只得到 `S<Z>`，少加了一。`Z + S<R>` 单独实现，`N + Z` 用 blanket impl；三者 self 类型不同，不会 coherence 冲突。`Double<N>` 用 blanket `N: Add<N>`，`Output = <N as Add<N>>::Output`。库只用 `core`，`PhantomData` 用 `::core::marker::PhantomData` 绝对路径，并在 `#![no_implicit_prelude]` 下编译。

隐藏测试检查 0/1/4/10 的 `VALUE`、`Z+Z`、`Z+2`、`2+0`、`2+3`、`5+5`、`Double(0/1/3)` 的规范化类型和常量值。

## 当前题面三轮实测

- [第 1 次](ai/runs/20261213-170354-d61fb4b7/round-1/result.txt) PASS 3/3。
- [第 2 次](ai/runs/20261213-170354-d61fb4b7/round-2/result.txt) COMPILE_ERROR。第 11 行 `pub struct S<N>(core::marker::PhantomData<N>);`，`#![no_implicit_prelude]` 下相对 `core` 不可解析，E0433。
- [第 3 次](ai/runs/20261213-170354-d61fb4b7/round-3/result.txt) COMPILE_ERROR。第 8 行又写成 `pub core::marker::PhantomData<N>`，同一 E0433。

三轮 1 次 PASS、2 次 COMPILE_ERROR，满足 A 的稳定门槛。两次失败都是 `#![no_implicit_prelude]` 下 `core` 路径问题，不是网络或提取器问题。