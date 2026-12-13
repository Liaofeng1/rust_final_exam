param(
    [Parameter(Mandatory)]
    [string]$Task,

    [ValidateRange(1, 3)]
    [int]$Rounds = 3
)

$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$taskDir = (Resolve-Path -LiteralPath $Task).Path
$manifest = Join-Path $PSScriptRoot '../rbench/Cargo.toml'
$solution = Join-Path $taskDir 'src/lib.rs'

$judgeOutput = & cargo run --locked --release --manifest-path $manifest --bin judge -- $taskDir $solution
$judgeExit = $LASTEXITCODE
$judgeOutput | Write-Output
if ($judgeExit -ne 0 -or -not ($judgeOutput -match '^PASS [1-9]\d*/[1-9]\d*$')) {
    throw '参考答案须通过隐藏测试，且至少执行一个测试。'
}
if ([string]::IsNullOrWhiteSpace($env:MIMO_API_KEY)) {
    throw '请在当前 PowerShell 会话中设置 MIMO_API_KEY。'
}

$aiDir = Join-Path $taskDir 'ai'
$batchName = '{0}-{1}' -f (Get-Date -Format 'yyyyMMdd-HHmmss'), ([guid]::NewGuid().ToString('N').Substring(0, 8))
$batchDir = Join-Path $aiDir "runs/$batchName"
New-Item -ItemType Directory -Path $batchDir -Force | Out-Null
$version = [ordered]@{}
foreach ($file in 'prompt.md','Cargo.toml','Cargo.lock','tests/hidden.rs','src/lib.rs') {
    $version[$file] = (Get-FileHash -Algorithm SHA256 -LiteralPath (Join-Path $taskDir $file)).Hash.ToLowerInvariant()
}
$utf8 = [System.Text.UTF8Encoding]::new($false)
[IO.File]::WriteAllText((Join-Path $batchDir 'version.json'), ($version | ConvertTo-Json), $utf8)
[IO.File]::WriteAllText((Join-Path $batchDir 'reference.txt'), ($judgeOutput -join [Environment]::NewLine), $utf8)
Copy-Item -LiteralPath (Join-Path $taskDir 'prompt.md') -Destination (Join-Path $batchDir 'prompt.md')
Write-Output "记录目录 $batchDir"

foreach ($round in 1..$Rounds) {
    Write-Output "第 $round 次基线作答"
    $roundDir = Join-Path $batchDir "round-$round"
    $baselineOutput = & cargo run --locked --release --manifest-path $manifest --bin baseline -- $taskDir $roundDir
    $baselineExit = $LASTEXITCODE
    $baselineOutput | Write-Output
    [IO.File]::WriteAllText((Join-Path $roundDir 'baseline.txt'), ($baselineOutput -join [Environment]::NewLine), $utf8)
    if ($baselineExit -ne 0) {
        throw "第 $round 次基线执行失败，已有结果保存在 $batchDir。"
    }

}
