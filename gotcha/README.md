# A · Rust 出题

[查看各题当前版本的 MiMo 判定与原始日志](验证记录.md)。

`tasks/` 放本次作业的 10 道候选题。各题的 `why.md` 记录考查的 Rust 概念和已有的基线结果。`template/` 是一份可复制的起步模板。

## 建第一道题

在本目录运行以下 PowerShell 命令。把 `01-xxx` 换成实际题名。

```powershell
Copy-Item -LiteralPath ./template -Destination ./tasks/01-xxx -Recurse
```

依次补齐 `prompt.md`、`src/lib.rs`、`tests/hidden.rs`。Cargo 包名保持为 `task`，隐藏测试只验证题面已经明确的要求。最后根据真实基线结果填写 `why.md`。

## 在本地复查十道参考答案

在本目录的 PowerShell 中运行以下命令。依赖已缓存时，`--offline` 可在断网环境运行。`--test hidden` 只执行该题的隐藏测试。

```powershell
Get-ChildItem ./tasks -Directory | Sort-Object Name | ForEach-Object {
    Write-Output $_.Name
    cargo test --offline --locked --manifest-path (Join-Path $_.FullName 'Cargo.toml') --test hidden
    if ($LASTEXITCODE -ne 0) { throw "本地测试失败 $($_.Name)" }
}
```

## 验证正解与基线

先在当前 PowerShell 会话设置 `MIMO_API_KEY`。若课程发的是独立的 API 地址，再将 `MIMO_BASE_URL` 设置为该地址的 API 根路径，工具会追加 `/chat/completions`。默认使用小米 MiMo 的官方地址。

```powershell
./run-baseline.ps1 -Task ./tasks/01-xxx
```

脚本先用课程的 `judge` 检查正解。通过后，依次运行三次课程包的 `baseline`。基线使用 `mimo-v2.6-pro`，temperature 为 1，开启 thinking，请求的生成预算为 128,000 tokens（含推理和最终代码），单次基线的模型调用和判题共用 20 分钟预算。模型响应通过流式 HTTP 接收，收齐最终代码后再判题。

如需使用课程原来的 16k 生成预算，在当前终端先设 `$env:MIMO_MAX_COMPLETION_TOKENS = '16000'`。同一批三次都使用同一个预算。每轮的实际预算会显示并存到日志。清除这个变量即可恢复 128k 默认值。

可以加 `-Rounds 1` 单跑一轮，先确认网关能返回代码。正式比较时，三轮须使用同一题面和同一预算。

脚本在 `ai/runs/` 下为每批新建目录，每批保存题面、参考答案判定和版本哈希。每次作答分别记录模型的最终文本 `response.md`、交给编译器的 `attempt.rs`、判定和详细测试输出 `result.txt`，以及含 token 统计的 `baseline.txt`。直接运行课程工具时，默认输出仍是 `ai/attempt.rs` 和 `ai/result.txt`。题目有效需要正解通过全部隐藏测试，且三次有效基线作答至少失败两次。完整模型代码出现编译错误或未通过隐藏测试，都可计作失败。网络中断、空答卷和提取器造成的截断单列。已复核题目的 `ai/verified.json` 指向对应三轮，`why.md` 给出实际错因。

等待模型期间，终端会显示网关响应阶段，并每 30 秒报告一次已等待时间。完整响应的日志还会记录停止原因、推理 token 数和输出代码字节数。网关未返回的字段标为 `unreported`。请求断开或超过时限时，当前轮写入 `request-error.txt`，脚本停止并保留此前已取得的结果。没有收到完整模型响应的轮次不算判题结果。
