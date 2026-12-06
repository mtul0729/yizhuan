#Requires -Version 7.0

param(
  [switch]$Lan,
  [switch]$NoBrowser,
  [ValidateRange(1, 65535)]
  [int]$Port = 8766
)

$ErrorActionPreference = 'Stop'

function Fail([string]$Message) {
  Write-Host ''
  Write-Host "错误：$Message" -ForegroundColor Red
  exit 1
}

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
Set-Location $RepoRoot

if (-not (Get-Command bun -ErrorAction SilentlyContinue)) {
  Fail '未找到 bun。请先安装 Bun：https://bun.sh/docs/installation'
}
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
  Fail '未找到 cargo。请先安装 Rust：https://rustup.rs/ ，并安装 Visual Studio Build Tools 的“使用 C++ 的桌面开发”。'
}

$StateBase = $env:LOCALAPPDATA
if (-not $StateBase) {
  if (-not $env:USERPROFILE) {
    Fail '无法确定用户目录：LOCALAPPDATA 与 USERPROFILE 都未设置。'
  }
  $StateBase = Join-Path $env:USERPROFILE 'AppData\Local'
}
$StateRoot = Join-Path $StateBase 'yizhuan'
$LegacyStateRoot = Join-Path $StateBase 'train-transfer'
if (-not (Test-Path $StateRoot) -and (Test-Path $LegacyStateRoot)) {
  try {
    Move-Item -LiteralPath $LegacyStateRoot -Destination $StateRoot
    Write-Host "已迁移本机状态目录：$LegacyStateRoot -> $StateRoot"
  } catch {
    Write-Warning "无法迁移 $LegacyStateRoot 到 $StateRoot：$($_.Exception.Message)；继续使用旧目录。"
    $StateRoot = $LegacyStateRoot
  }
}
$DataDir = Join-Path $StateRoot 'data'
$WwwDir = Join-Path $StateRoot 'www'
$CacheDir = Join-Path $StateRoot 'cache\lulutong'

New-Item -ItemType Directory -Force -Path $DataDir, $WwwDir, $CacheDir | Out-Null

$listener = $null
try {
  $listener = Get-NetTCPConnection -LocalPort $Port -State Listen -ErrorAction SilentlyContinue
} catch {
  $listener = $null
}
if ($listener) { Fail "端口 $Port 已被占用。请关闭占用程序，或用 -Port 换一个端口。" }

if (-not (Test-Path (Join-Path $DataDir '列车时刻表.txt'))) {
  $SeedDir = Join-Path $RepoRoot 'data\base'
  if (Test-Path $SeedDir) {
    Write-Host "首次运行：从 data\base 播种公开数据文件到 $DataDir"
    Get-ChildItem $SeedDir -File |
      Where-Object { $_.Name -notlike 'snapshots.db*' } |
      ForEach-Object { Copy-Item $_.FullName (Join-Path $DataDir $_.Name) -Force }
  }
  Write-Host '尚无时刻表数据，启动后请在“数据更新/设置”中配置数据源，或运行：'
  Write-Host '  yizhuan data source set <source.json 地址>'
  Write-Host '  yizhuan update --apply'
}

if (-not (Test-Path (Join-Path $RepoRoot 'node_modules'))) {
  Write-Host '安装前端依赖（bun install）...'
  & bun install
  if ($LASTEXITCODE -ne 0) { Fail 'bun install 失败。' }
}

Write-Host '构建 Web 前端...'
$env:TRAIN_DATA_DIR = $DataDir
$env:TRAIN_OUT_DIR = $WwwDir
& bun run build
if ($LASTEXITCODE -ne 0) { Fail 'Web 构建失败。' }

Write-Host '构建 Rust 服务（首次编译可能需要几分钟）...'
& cargo build --release -p train-service
if ($LASTEXITCODE -ne 0) {
  Fail 'Rust 构建失败。请确认已安装 Visual Studio Build Tools 的“使用 C++ 的桌面开发”。'
}

$ServerExe = Join-Path $RepoRoot 'target\release\yizhuan-server.exe'
if (-not (Test-Path $ServerExe)) { Fail "找不到服务程序：$ServerExe" }

$BindHost = '127.0.0.1'
if ($Lan) { $BindHost = '0.0.0.0' }
$Url = "http://127.0.0.1:$Port/"

$env:TRAIN_WWW_DIR = $WwwDir
$env:TRAIN_DATA_DIR = $DataDir
$env:TRAIN_UPDATE_CACHE = $CacheDir
$env:TRAIN_WEB_HOST = $BindHost
$env:TRAIN_WEB_PORT = "$Port"

if (-not $NoBrowser) {
  Start-Job -ScriptBlock {
    param($Target)
    Start-Sleep -Seconds 2
    Start-Process $Target
  } -ArgumentList $Url | Out-Null
}

Write-Host ''
Write-Host "驿转已启动：$Url" -ForegroundColor Green
Write-Host "数据目录：$DataDir"
if ($Lan) {
  Write-Host '已监听 0.0.0.0；手机访问前请在 Windows 防火墙中放行该端口，仅限可信局域网。' -ForegroundColor Yellow
  $ips = Get-NetIPAddress -AddressFamily IPv4 -ErrorAction SilentlyContinue |
    Where-Object { $_.IPAddress -notlike '127.*' } |
    Select-Object -ExpandProperty IPAddress -Unique
  foreach ($ip in $ips) { Write-Host "  手机访问：http://${ip}:$Port/" }
}
Write-Host '按 Ctrl+C 停止服务。' -ForegroundColor DarkGray
Write-Host ''

& $ServerExe
$code = $LASTEXITCODE
Get-Job | Remove-Job -Force -ErrorAction SilentlyContinue
exit $code
