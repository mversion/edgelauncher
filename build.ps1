# Builds a self-contained TrayLauncher (no .NET install needed) and its installer.
# Needs the .NET 10 SDK and Inno Setup 6 (winget install JRSoftware.InnoSetup).
# Output: installer\TrayLauncher-Setup-<version>.exe, version from TrayLauncher.csproj.
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot

[xml]$proj = Get-Content TrayLauncher.csproj
$version = ($proj.Project.PropertyGroup | ForEach-Object { $_.Version } | Where-Object { $_ } | Select-Object -First 1)
if (-not $version) { throw "No <Version> in TrayLauncher.csproj" }

if (Test-Path publish) { Remove-Item publish -Recurse -Force }
dotnet publish TrayLauncher.csproj -c Release -r win-x64 --self-contained true -o publish `
    -p:PublishSingleFile=true -p:IncludeNativeLibrariesForSelfExtract=true `
    -p:EnableCompressionInSingleFile=true -p:DebugType=none
if ($LASTEXITCODE -ne 0) { throw "dotnet publish failed" }

$iscc = @("$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe",
          "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
          "$env:ProgramFiles\Inno Setup 6\ISCC.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) { throw "Inno Setup 6 not found. Install it with: winget install JRSoftware.InnoSetup" }
& $iscc /Q "/DAppVersion=$version" "/DPackageDir=publish" installer.iss
if ($LASTEXITCODE -ne 0) { throw "Inno Setup failed" }

$setup = Get-Item "installer\TrayLauncher-Setup-$version.exe"
"{0} ({1:N1} MB)" -f $setup.FullName, ($setup.Length / 1MB)
