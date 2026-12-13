# 跨切片的模板替换

实现 `pub fn render_parts<'a,F>(parts:&[&'a str],lookup:F)->Result<std::borrow::Cow<'a,str>,RenderError> where F:FnMut(&str)->Option<&'a str>`。从左到右把各输入切片当成同一 UTF-8 字节流。空切片可出现在任何位置。调用结束后结果可比存放切片的外层数组活得更久。

`$$` 发出第一个美元符号的源切片，`${name}` 发出查到的值，不再解释值。其他字符（含落单的美元符号）是普通文本。普通文本的一个片段是同一个输入切片内、两个特殊标记之间的最大连续文本。每个转义和替换各算一个独立片段。忽略空片段。没有输出片段时借用空串；恰好一段时直接借用实际源片段；多段时返回 Owned，即使源切片在内存中相邻。

公开 `#[derive(Debug,PartialEq,Eq)] pub enum ErrorKind { Unclosed, InvalidName, UnknownName }` 和同样派生三个 trait 的 `pub struct RenderError {pub offset:usize,pub kind:ErrorKind}`。遇到 `${` 后先找第一个右花括号，无则 Unclosed，再按 ASCII 的 [A-Za-z_][A-Za-z0-9_]* 检查名字。合法才调用 lookup，None 报 UnknownName。offset 为开头美元在拼接字节流中的位置。遇首错即停，每个处理到的合法出现各查询一次。

名字若实际位于单个切片内，传给回调的 &str 必须直接引用该处；若跨切片，可以临时拼出名字。当实际已发出的非空片段不超过一个，且已查询的跨切片名字均不超过 32 **字节**时，函数自身禁止申请堆内存。这一规则包括错误返回和任意多个空替换。回调自己的分配排除在外。时间 O(输入字节数 + 切片数 + 输出字节数)，使用标准库及 safe Rust。
