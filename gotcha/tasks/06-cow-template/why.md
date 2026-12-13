# 跨切片的模板替换

本题考查内外两层切片的生命周期、源切片身份、临时名字的借用和 Cow。参考实现用分片编号、片内字节位置及全局偏移定位标记。短名字跨片时用栈缓冲，同片名字直接交给回调。测试遍历多个 UTF-8 分片位置并测量当前线程的实际分配。上一版浅栈递归模板已被模型做对两次。

当前题面的三轮实测（同一题面、temperature 1、thinking 开启、128k 预算）：

- [第 1 次](ai/runs/20261213-142236-75794cfb/round-1/result.txt) PASS 5/5，模型一次做对。
- [第 2 次](ai/runs/20261213-142236-75794cfb/round-2/result.txt) TEST_FAIL 4/5。`names_from_one_piece_borrow_even_at_boundary` 失败：名字 160 字节全在同一个源切片里，按题面应把该切片直接交给回调，模型却复制到临时缓冲区；测试比较 `name.as_ptr()` 与源切片指针，报左右地址不同。
- [第 3 次](ai/runs/20261213-142236-75794cfb/round-3/result.txt) TEST_FAIL 2/5。三处错因：`is_valid_name`（第 161 行）和 `copy_name`（第 192 行）按连续切片读取名字，没有跳过中间的空切片，名字跨空切片时被判成 `InvalidName`（`lookup_order_and_token_splits` 在 offset 7 报错）；`copy_name` 对所有跨切片名字一律复制，即使名字实际完整落在单个切片里，违反“直接借用源切片”的指针身份要求；`Emit::push`/`finish`（第 48、67 行）在复制过的名字之后强制走 `String` 路径，单片段也应返回 `Cow::Borrowed`，于是 `zero_allocation_threshold_and_error_precedence` 失败。

三轮里有 1 次 PASS、2 次 TEST_FAIL，满足 A 的稳定门槛。这里的失败都是运行时语义错误（名字边界、空切片、Cow 借用身份），不是网络或提取器问题。

[上一版题面和验证记录](ai/runs/20261213-054508-9c0d81be/task-version/prompt.md)