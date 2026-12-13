# 可以借用输出的模板展开

扫描一个 UTF-8 字符串，展开变量，同时在输出能直接借用时避免复制。

```rust
use std::borrow::Cow;

#[derive(Debug, PartialEq, Eq)]
pub enum ErrorKind { Unclosed, InvalidName, UnknownName }

#[derive(Debug, PartialEq, Eq)]
pub struct RenderError {
    pub offset: usize,
    pub kind: ErrorKind,
}

pub fn render<'a, F>(template: &'a str, lookup: F) -> Result<Cow<'a, str>, RenderError>
where
    F: FnMut(&str) -> Option<&'a str>;
```

- 从左到右解析。`$$` 输出一个字面 `$`，其片段取原模板中第一个 `$` 的切片。`${name}` 用 `lookup("name")` 的值替换，返回值原样插入，不递归解析。除此之外的字符都是普通文本，包括落单的 `$`。
- 变量名符合 `[A-Za-z_][A-Za-z0-9_]*`。遇到 `${` 后先找第一个 `}`，没有则报 `Unclosed`，找到再检查名字，不合法报 `InvalidName`。合法但回调返回 `None` 报 `UnknownName`。所有错误偏移都指向开头的 `$` 在原模板中的零基字节位置。处理遇到第一个错误就结束。
- 每个语法合法并被处理到的变量出现位置调用一次回调，包括重名变量，不提前查询也不缓存。
- 普通文本按两个语法标记之间的最大连续切片视为一个片段，每次替换和每次 `$$` 各是一个片段。忽略空片段。零个非空片段时返回 `Cow::Borrowed("")`，恰好一个时直接借用原片段，多个时返回 `Cow::Owned`。模板和查到的值都可以来自局部变量。使用标准库和 safe Rust。

例如模板 `"前缀${empty}"` 在变量为空串时应借用原模板的 `"前缀"` 切片。

## 展开嵌套配置

另提供一个会递归解释查到的值的入口。原 `render` 仍只替换一层。

```rust
#[derive(Debug, PartialEq, Eq)]
pub enum ExpansionKind { Syntax(ErrorKind), Cycle }
#[derive(Debug, PartialEq, Eq)]
pub struct ExpansionError<'a> {
    pub source: Option<&'a str>,
    pub offset: usize,
    pub kind: ExpansionKind,
}
pub fn expand<'a, F>(template: &'a str, lookup: F)
    -> Result<Cow<'a, str>, ExpansionError<'a>>
where F: FnMut(&str) -> Option<&'a str>;
```

每个文本独立使用原语法，深度优先、从左到右处理。输出片段只按各层实际发出的非空文字/转义计数，跨层不合并。零片段、单片段、多片段的所有权规则与 render 相同，单片段直接指向实际产生它的源切片。

进入变量前，如同名变量已在当前展开路径，直接报 Cycle，也不为此出现位置调用 lookup。退出变量后允许再次查询同名变量，回调可返回不同结果，禁止缓存。错误的 source 是出错文本所属变量的名字，根模板为 None。offset 是那个文本内的字节偏移，指向出错标记的第一个美元符号。未闭合优先于名字校验，合法名字才检查环、查询值。支持至少 20,000 层，调用栈空间不能随嵌套深度增长。

## 小模板的内存约定

render 和 expand 都有零分配快速路径。若本次调用中同时活动的变量名最多为 8 个（根模板不计），并且在返回前实际产生了至多一个非空片段，函数自身不得申请堆内存。该要求适用于成功和错误返回，也适用于许多先后出现但值为空的变量；回调自身的分配排除在外。超过这一范围仍须给出完全相同的解析结果，且保留已有的深链要求。
