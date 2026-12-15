# Builds dist\PodPeek-Setup-<version>.exe and dist\PodPeek-<version>-win-x64-portable.zip
# The version comes from Cargo.toml. Needs Rust and Inno Setup 6.
#   .\build-installer.ps1
param(
    [string]$Iscc = "",
    # Extra ISCC arguments. This builds a setup that can be tried without touching an installed PodPeek:
    #   -IsccArgs '/DAppName=PodPeekTest','/DAppGuid=0B1F7C52-5D0E-4C55-9B57-6C1B1B7D7E11'
    [string[]]$IsccArgs = @()
)

$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot
$dist = Join-Path $root 'dist'
$exe = Join-Path $root 'target\release\PodPeek.exe'

$version = (Select-String -Path "$root\Cargo.toml" -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value

# 1. One exe without dependencies: runs on any Windows 10/11 x64. Run from the root so .cargo\config.toml applies.
Push-Location $root
try {
    cargo build --release --locked
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
} finally { Pop-Location }

# 2. Installer
if (-not $Iscc) {
    $found = Get-Command iscc.exe -ErrorAction SilentlyContinue
    $candidates = @(
        $(if ($found) { $found.Source }),
        "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe",
        "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
        "$env:ProgramFiles\Inno Setup 6\ISCC.exe"
    ) | Where-Object { $_ -and (Test-Path $_) }
    $Iscc = $candidates | Select-Object -First 1
}
if (-not $Iscc) { throw "Inno Setup 6 (ISCC.exe) not found. Install it or pass -Iscc <path>." }

$url = "https://github.com"
$remote = $null
try {
    $ErrorActionPreference = 'Continue'
    $remote = git -C $root remote get-url origin 2>$null
} catch { } finally { $ErrorActionPreference = 'Stop' }
if ($remote -and $remote -match '^https://') { $url = ($remote -replace '\.git$', '') }

& $Iscc /Qp "/DAppVersion=$version" "/DAppUrl=$url" @IsccArgs "$root\installer\PodPeek.iss"
if ($LASTEXITCODE -ne 0) { throw "ISCC failed" }

# 3. Portable zip
$zip = Join-Path $dist "PodPeek-$version-win-x64-portable.zip"
Compress-Archive -Path $exe, "$root\LICENSE" -DestinationPath $zip -Force

Get-ChildItem $dist -File -Filter "*$version*" | ForEach-Object { "{0}  {1:N1} MB" -f $_.Name, ($_.Length / 1MB) }
