# 可并发调整的 RAII 配额

实现一个可以在多个线程间借用的配额池。获取配额返回一个 RAII 令牌，销毁令牌自动释放配额。调用者可以在有令牌存活时调整容量。

```rust
pub const MAX_LIMIT: usize = usize::MAX >> (usize::BITS / 2);

#[derive(Debug, PartialEq, Eq)]
pub enum ResizeError { TooLarge, InUse(usize) }

pub struct Pool { /* 私有字段 */ }
pub struct Permit<'a> { /* 私有字段 */ }

impl Pool {
    pub fn new(limit: usize) -> Result<Self, ResizeError> where Self: Sized;
    pub fn acquire(&self, units: usize) -> Option<Permit<'_>>;
    pub fn resize(&self, limit: usize) -> Result<(), ResizeError>;
    pub fn snapshot(&self) -> (usize, usize);
}

impl<'a> Permit<'a> {
    pub fn units(&self) -> usize;
    pub fn split(&mut self, units: usize) -> Option<Permit<'a>>;
    pub fn merge(&mut self, other: Permit<'a>) -> Result<(), Permit<'a>>;
}
```

- `snapshot` 返回同一个瞬间的 `(容量, 已占用)`，创建时占用为零。创建或调整的容量超过 `MAX_LIMIT` 时返回 `TooLarge`。容量允许为零。
- `acquire(0)` 返回 `None`。对正数，只在某个实际观察到的状态可用量不够时返回 `None`，否则成功占用配额。极大请求量也要正常返回。
- `resize` 仅在当前已占用量不超过新容量时成功。否则返回 `InUse(当时占用量)`，且调整失败时不改变状态。获取、释放、调整和快照在并发下必须可线性化，始终满足占用量不超过容量。
- `split(n)` 拆出恰好 `n` 单位，原令牌减去同样的数量。 `n = 0` 或超过令牌数量时返回 `None`，原令牌不变。允许拆走全部，留下零单位的原令牌。
- `merge` 只合并来自同一个池实例的令牌。成功时其他令牌的数量转给当前令牌。失败时原样通过 `Err(other)` 返还另一枚令牌，当前令牌也不变。拆分和合并均不改变池的占用量。令牌销毁将其仍持有的单位释放一次。
- 用 safe Rust 和标准库。池的配额状态存于一个 `AtomicUsize`，不使用互斥锁或堆分配。池可以在线程间共享，令牌可以跨线程移动。

## 原子地更换一组令牌

```rust
impl Pool {
    pub fn exchange<'a, const N: usize, const M: usize>(
        &'a self, give: [Permit<'a>; N], want: [usize; M],
    ) -> Result<[Permit<'a>; M], [Permit<'a>; N]>;
}
```

仅当 give 的每枚令牌（包括零单位令牌）都来自本池、want 的每个数量都为正，并且在交回这些配额后有足够容量，交换才成功。成功时旧令牌失效，返回按 want 顺序持有各自数量的新令牌。失败时返回原输入数组，顺序、来源和每枚令牌的单位数保持原样；交换自身不改变任何池的占用。计量和超过 usize 可表示范围时也要正常失败。N、M 可以为零，因此同一接口支持批量获取和释放。

一次交换对并发的 acquire、resize、exchange 和 snapshot 是单个可线性化操作。即使数组中有多个令牌，其他线程也不能在中途占用刚归还的单位或看到逐步获取/释放的瞬间。继续使用单个 AtomicUsize 保存配额状态，无堆分配，不泄漏令牌。
