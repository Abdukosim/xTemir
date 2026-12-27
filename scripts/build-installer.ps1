<#
Builds xtemir + RDP + VNC plugins and one Setup.exe (Inno Setup 6) on Windows.

  powershell -ExecutionPolicy Bypass -File scripts\build-installer.ps1

Options:
  -RdpDir / -VncDir   checkouts of xTemir-rdp / xTemir-vnc (default: ..\xTemir-rdp, ..\xTemir-vnc)
  -NoPlugins          build the Setup.exe without RDP/VNC
  -RdpExe / -VncExe   use a ready xtemir-rdp.exe / xtemir-vnc.exe instead of building
Result: dist\xtemir-<version>-windows-x64-setup.exe
#>
param(
  [string]$RdpDir = "..\xTemir-rdp",
  [string]$VncDir = "..\xTemir-vnc",
  [string]$RdpExe,
  [string]$VncExe,
  [switch]$NoPlugins
)
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

function Build-Plugin($dir, $exeName, $given) {
  if ($given) { return (Resolve-Path $given).Path }
  if (-not (Test-Path $dir) -and (Get-Command git -ErrorAction SilentlyContinue)) {
    $name = if ($exeName -like "*rdp*") { "xTemir-rdp" } else { "xTemir-vnc" }
    git clone "https://github.com/Abdukosim/$name" $dir
  }
  if (-not (Test-Path $dir)) { throw "Folder $dir not found. Clone the plugin repository there or pass the ready exe." }
  Push-Location $dir
  try { cargo build --release; if ($LASTEXITCODE) { throw "cargo build failed in $dir" } } finally { Pop-Location }
  return (Resolve-Path (Join-Path $dir "target\release\$exeName")).Path
}

cargo build --release
if ($LASTEXITCODE) { throw "cargo build failed" }

$stage = Join-Path $root "dist\stage"
if (Test-Path $stage) { Remove-Item $stage -Recurse -Force }
$plugins = @()
if (-not $NoPlugins) {
  $rdp = Build-Plugin $RdpDir "xtemir-rdp.exe" $RdpExe
  $vnc = Build-Plugin $VncDir "xtemir-vnc.exe" $VncExe
  $plugins = @(@("rdp", $rdp, $RdpDir, "xtemir-rdp.exe"), @("vnc", $vnc, $VncDir, "xtemir-vnc.exe"))
}
foreach ($p in $plugins) {
  $d = Join-Path $stage $p[0]
  New-Item -ItemType Directory $d -Force | Out-Null
  $toml = Join-Path $p[2] "plugin\plugin.toml"
  if (-not (Test-Path $toml)) { throw "$toml not found" }
  Copy-Item $toml $d
  Copy-Item $p[1] (Join-Path $d $p[3])
  Set-Content -Path (Join-Path $d ".autoenable") -Value "" -NoNewline
}

$v = (Select-String -Path Cargo.toml -Pattern '^version = "(.*)"').Matches[0].Groups[1].Value
$iscc = @("${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe", "$env:ProgramFiles\Inno Setup 6\ISCC.exe", "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) { throw "Inno Setup 6 not found. Install it: winget install JRSoftware.InnoSetup" }
& $iscc "/DAppVersion=$v" installer\xtemir.iss
if ($LASTEXITCODE) { throw "ISCC failed" }
Write-Host "Done: dist\xtemir-$v-windows-x64-setup.exe"
