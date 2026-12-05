# Builds dist\PodPeek-Setup-<version>.exe and dist\PodPeek-<version>-win-x64-portable.zip
# Needs the .NET 8 SDK and Inno Setup 6.
#   .\build-installer.ps1 -Version 0.1.0
param(
    [string]$Version = "0.1.0",
    [string]$Iscc = ""
)

$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot
$dist = Join-Path $root 'dist'
$app = Join-Path $dist 'PodPeek'

# 1. Self-contained publish: runs on any Windows 10/11 x64 without installing .NET
if (Test-Path $app) { Remove-Item $app -Recurse -Force }
dotnet publish "$root\PodPeek.csproj" -c Release -r win-x64 --self-contained true `
    -p:Version=$Version -p:SatelliteResourceLanguages=en -p:DebugType=none -p:DebugSymbols=false `
    -o $app
if ($LASTEXITCODE -ne 0) { throw "dotnet publish failed" }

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

& $Iscc /Qp "/DAppVersion=$Version" "/DAppUrl=$url" "$root\installer\PodPeek.iss"
if ($LASTEXITCODE -ne 0) { throw "ISCC failed" }

# 3. Portable zip (a PodPeek folder inside)
$zip = Join-Path $dist "PodPeek-$Version-win-x64-portable.zip"
if (Test-Path $zip) { Remove-Item $zip -Force }
Compress-Archive -Path $app -DestinationPath $zip

Get-ChildItem $dist -File | ForEach-Object { "{0}  {1:N1} MB" -f $_.Name, ($_.Length / 1MB) }
