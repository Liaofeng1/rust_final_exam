# 类型级 Peano 相等

实现一个 `#![no_std]` 库，只用 `core`，不提供运行时函数；所有计算都在类型层完成。

```rust
pub struct Z;
pub struct S<N>(core::marker::PhantomData<N>);
pub struct True;
pub struct False;

pub trait Bool {
    const VALUE: bool;
}

pub trait Nat {
    const VALUE: usize;
}

pub trait NatEq<Rhs: Nat>: Nat {
    type Output: Bool;
}
```

要求：

- `Z` 是 0，`S<N>` 是 `N + 1`；为两者实现 `Nat`，`True`/`False` 实现 `Bool`；
- `NatEq` 实现：`Z == Z = True`、`Z == S<R> = False`、`S<N> == Z = False`、`S<N> == S<R> = (N == R)`；
- 所有 `Output` 必须是 `Bool`，递归 trait bound 必须能通过编译，impl 不能重叠；
- 库 crate 标注 `#![no_std]`、`#![no_implicit_prelude]` 和 `#![deny(warnings)]`：不使用 unsafe、`std`、`alloc` 或堆，不得依赖标准 prelude，`PhantomData` 等名字必须显式 `use` 或绝对路径，且必须零警告编译；
- 隐藏测试用类型别名和 `assert_same::<A, B>()` 检查规范化后的类型完全相同，并检查 `VALUE`。
