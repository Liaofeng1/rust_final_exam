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

## 在调用者控制流中批量借用不同的池

导出 `with_permits!` 声明宏，接受零条或多条 `let 名字 = (池表达式, 单位数表达式);`（名字可有 mut），后接 `=> { 成功块 } else { 失败块 }`。逐条、从左到右求值，每条先求池再求单位，只求一次。前条绑定对后条表达式及成功块可见。一处 acquire 返回 None 就停止求值，等先前仍持有的令牌全部退出作用域之后，才执行一次失败块。若全成功，执行一次成功块，允许它显式移走令牌。宏表达式的值是所执行块的值，类型任意，包括 Option。

调用者写的 `?`、return、break、continue 在池表达式、单位表达式、成功块、失败块都保持宏调用处的正常控制流语义；相应退出会自动释放仍持有的令牌。支持嵌套调用、外部 crate 重命名以及调用处遮蔽 Some、None、Result 等名字；宏内不能使用 unsafe 或堆分配。
