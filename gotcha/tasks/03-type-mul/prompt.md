# 类型级 Peano 乘法

实现一个 `#![no_std]` 库，只用 `core`，不提供运行时函数；所有计算都在类型层完成。

```rust
pub struct Z;
pub struct S<N>(core::marker::PhantomData<N>);

pub trait Nat {
    const VALUE: usize;
}

pub trait Add<Rhs: Nat>: Nat {
    type Output: Nat;
}

pub trait Mul<Rhs: Nat>: Nat {
    type Output: Nat;
}
```

要求：

- `Z` 是 0，`S<N>` 是 `N + 1`；为两者实现 `Nat`；
- `Add` 实现：`N + Z = N`、`Z + S<R> = S<R>`、`S<N> + S<R> = S<N + S<R>>`；
- `Mul` 实现：`N * Z = Z`、`Z * S<R> = Z`、`S<N> * S<R> = (N * S<R>) + S<R>`；
- 所有 `Output` 必须是 `Nat`，递归 trait bound 必须能通过编译，impl 不能重叠；
- 库 crate 标注 `#![no_std]` 和 `#![no_implicit_prelude]`：不使用 unsafe、`std`、`alloc` 或堆，不得依赖标准 prelude，`PhantomData` 等名字必须显式 `use` 或绝对路径；库必须在零警告下编译；
- 隐藏测试用类型别名和 `assert_same::<A, B>()` 检查规范化后的类型完全相同，并检查 `VALUE`。
