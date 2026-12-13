# 增量 UTF-8 解码器

网络读取得到任意大小的字节块。实现一个严格的 UTF-8 解码器，让调用者在每个字符完整时立刻收到字符，并能报告跨块的准确错误位置。

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodeError {
    Invalid { start: usize, at: usize },
    Incomplete { start: usize },
    Closed,
}

pub struct Decoder { /* 私有字段 */ }

impl Decoder {
    pub fn new() -> Self;
    pub fn feed(&mut self, bytes: &[u8], emit: impl FnMut(char)) -> Result<(), DecodeError>;
    pub fn finish(&mut self) -> Result<(), DecodeError>;
}
```

- `feed` 接受空块或任意拆块。每个完整有效的 Unicode 标量值原样交给 `emit` 一次，保持顺序。块结尾的不完整字符先保留，下一块继续。
- 遇到第一个不合法的字节时立刻返回 `Invalid` 并停止处理。所有位置都是从整个流开头算起的零基字节偏移。`start` 是此次字符尝试的起点，`at` 是使当前前缀首次变成不可能合法的字节。例如 `[0x61, 0xE0]` 后接 `[0x80]` 时，先发出 `'a'`，之后返回 `Invalid { start: 1, at: 2 }`。过长编码、代理项及超出 U+10FFFF 的编码都无效。
- `finish` 时如果仍缺字符尾部，返回 `Incomplete`。任何 `Invalid` 或 `Incomplete` 一旦发生，之后的 `feed` 和 `finish` 都返回第一次的错误，且不再发出字符。
- 成功的 `finish` 可重复调用，仍然成功。成功结束后的任何 `feed` 返回 `Closed`，包括空块。
- 假设累计接收到的字节数不超过 `usize::MAX`。解码器使用固定大小状态，不申请堆内存，且整个字节流只线性处理一次。可用标准库和 safe Rust。

## 消费者可以拒绝接收当前字符

```rust
#[derive(Debug, PartialEq, Eq)]
pub enum FeedError<E> {
    Decode(DecodeError),
    Rejected { consumed: usize, error: E },
}
impl Decoder {
    pub fn feed_retry<E>(&mut self, bytes: &[u8],
        emit: impl FnMut(char) -> Result<(), E>) -> Result<(), FeedError<E>>;
}
```

两种 feed 和 finish 共用一份流状态及绝对偏移。成功接收一个字符时才提交它；输入块正常结束时仍按原规则保存末尾的合法半个字符。若消费者对一个完整字符返回 Err(e)，立即转交原错误，不再处理后缀。`consumed` 是本次块内、已提交到上一个成功字符末尾的字节数，未成功交付过则为 0。解码器回到这一提交点（或本次调用前的状态），包括恢复上块遗留的字符前缀。以 `bytes[consumed..]` 重试可重新交付该字符，也可换成其他合法后续。消费者 panic 时同样恢复到该点并继续展开。已成功交付的字符不撤回，拒收不使解码器进入永久错误。编码错误和 Closed 则返回 `FeedError::Decode`。不给 E 增加任何 trait 约束。

例如先 feed 单字节 F0，再 feed_retry 输入 9F A6 80 41。若拒收螃蟹字符，consumed = 0，仅之前的 F0 保留；若接受螃蟹再拒收 A，consumed = 3。
