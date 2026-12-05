#Requires -Version 7.0
[CmdletBinding()]
param(
  [string]$Version = '0.0.1',
  [string]$OutDir = ''
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
Set-Location $RepoRoot

if ($Version -notmatch '^\d+\.\d+\.\d+$') {
  throw "版本号必须是 x.y.z：$Version"
}

if (-not $OutDir) {
  $OutDir = Join-Path $RepoRoot 'artifacts\windows'
}
$OutDir = [IO.Path]::GetFullPath($OutDir)
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

$Payload = Join-Path $RepoRoot 'artifacts\payload'
if (Test-Path $Payload) {
  Remove-Item $Payload -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $Payload | Out-Null

Write-Host '==> 构建 Web 前端'
$env:TRAIN_DATA_DIR = Join-Path $RepoRoot 'data\base'
$env:TRAIN_OUT_DIR = Join-Path $RepoRoot 'packages\ui-web\dist'
& bun run build
if ($LASTEXITCODE -ne 0) { throw 'Web 构建失败' }

Write-Host '==> 构建 Rust 服务与启动器'
& cargo build --release -p train-service
if ($LASTEXITCODE -ne 0) { throw 'Rust 构建失败' }

$ReleaseDir = Join-Path $RepoRoot 'target\release'
Copy-Item (Join-Path $ReleaseDir 'yizhuan-server.exe') $Payload
Copy-Item (Join-Path $ReleaseDir 'yizhuan-launcher.exe') $Payload
Copy-Item -Path (Join-Path $RepoRoot 'packages\ui-web\dist') -Destination (Join-Path $Payload 'www') -Recurse

$SeedTarget = Join-Path $Payload 'data\base'
New-Item -ItemType Directory -Force -Path $SeedTarget | Out-Null
Get-ChildItem (Join-Path $RepoRoot 'data\base') -File |
  Where-Object { $_.Name -notlike 'snapshots.db*' } |
  Copy-Item -Destination $SeedTarget

Write-Host '==> 生成图标'
Add-Type -AssemblyName System.Drawing
$IconPath = Join-Path $Payload 'yizhuan.ico'
$bitmap = [Drawing.Bitmap]::new(256, 256)
$graphics = [Drawing.Graphics]::FromImage($bitmap)
try {
  $graphics.SmoothingMode = [Drawing.Drawing2D.SmoothingMode]::AntiAlias
  $graphics.TextRenderingHint = [Drawing.Text.TextRenderingHint]::AntiAliasGridFit
  $graphics.Clear([Drawing.Color]::FromArgb(15, 23, 42))
  $font = [Drawing.Font]::new(
    'Microsoft YaHei',
    [single]133,
    [Drawing.FontStyle]::Bold,
    [Drawing.GraphicsUnit]::Pixel
  )
  try {
    $format = [Drawing.StringFormat]::new()
    $format.Alignment = [Drawing.StringAlignment]::Center
    $format.LineAlignment = [Drawing.StringAlignment]::Center
    $rect = [Drawing.RectangleF]::new(0, 0, 256, 256)
    $graphics.DrawString('驿', $font, [Drawing.Brushes]::White, $rect, $format)
  } finally {
    $font.Dispose()
  }
  $pngStream = [IO.MemoryStream]::new()
  $bitmap.Save($pngStream, [Drawing.Imaging.ImageFormat]::Png)
  $pngBytes = $pngStream.ToArray()
} finally {
  $graphics.Dispose()
  $bitmap.Dispose()
}

$iconStream = [IO.File]::Create($IconPath)
$writer = [IO.BinaryWriter]::new($iconStream)
try {
  $writer.Write([UInt16]0)
  $writer.Write([UInt16]1)
  $writer.Write([UInt16]1)
  $writer.Write([Byte]0)
  $writer.Write([Byte]0)
  $writer.Write([Byte]0)
  $writer.Write([Byte]0)
  $writer.Write([UInt16]1)
  $writer.Write([UInt16]32)
  $writer.Write([UInt32]$pngBytes.Length)
  $writer.Write([UInt32]22)
  $writer.Write($pngBytes)
} finally {
  $writer.Dispose()
  $iconStream.Dispose()
}

Write-Host '==> 查找 Inno Setup'
$candidates = @()
$programFilesX86 = ${env:ProgramFiles(x86)}
if ($programFilesX86) {
  $candidates += Join-Path $programFilesX86 'Inno Setup 6\ISCC.exe'
}
if ($env:ProgramFiles) {
  $candidates += Join-Path $env:ProgramFiles 'Inno Setup 6\ISCC.exe'
}
$iscc = $candidates | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
if (-not $iscc) {
  $command = Get-Command ISCC.exe -ErrorAction SilentlyContinue
  if ($command) { $iscc = $command.Source }
}
if (-not $iscc) {
  throw '找不到 ISCC.exe，请先安装 Inno Setup 6'
}

$hasChinese = Test-Path (Join-Path (Split-Path $iscc) 'Languages\ChineseSimplified.isl')
$defines = @(
  "/DAppVersion=$Version",
  "/DPayloadDir=$Payload",
  "/DOutDir=$OutDir",
  "/DIconPath=$IconPath",
  "/DRepoRoot=$RepoRoot"
)
if ($hasChinese) {
  $defines += '/DHasChinese=1'
}

Write-Host '==> 生成安装包'
& $iscc @defines (Join-Path $PSScriptRoot 'yizhuan.iss')
if ($LASTEXITCODE -ne 0) { throw 'Inno Setup 编译失败' }

$setup = Join-Path $OutDir "yizhuan-$Version-x64-setup.exe"
if (-not (Test-Path $setup)) { throw "安装包未生成：$setup" }

Get-FileHash -Algorithm SHA256 $setup |
  ForEach-Object { "$($_.Hash.ToLower())  $(Split-Path $_.Path -Leaf)" } |
  Set-Content -Encoding utf8 (Join-Path $OutDir "yizhuan-$Version-x64-setup.exe.sha256")

@'
驿转 Windows 安装包

1. 双击 yizhuan-0.0.1-x64-setup.exe。
2. 安装包未做代码签名，SmartScreen 可能提示“未知发布者”：
   点击“更多信息”，再点“仍要运行”。
3. 默认安装到当前用户目录，不需要管理员权限。
4. 安装完成后会启动驿转，并在浏览器打开 http://127.0.0.1:8766/。

卸载：Windows 设置 → 应用 → 已安装的应用 → 驿转 → 卸载。
'@ | Set-Content -Encoding utf8 (Join-Path $OutDir 'install.txt')

Write-Host "==> 完成：$setup"
