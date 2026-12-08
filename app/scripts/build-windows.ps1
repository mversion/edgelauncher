# Build the Edge Launcher Windows installer (NSIS), signed for the in-app updater.
#
#   pwsh -File scripts\build-windows.ps1                  # installer in dist-windows
#   pwsh -File scripts\build-windows.ps1 -Install         # and install it here (passive)
#   pwsh -File scripts\build-windows.ps1 -Public -Notes "What changed"
#                                                          # release files for publish-github.ps1
#   pwsh -File scripts\build-windows.ps1 -Version 2.0.1   # build another version without editing tauri.conf.json
#
# The version is tauri.conf.json's (semver) unless -Version is given.
#
# Updates are signed with the key in %USERPROFILE%\.tauri\edgelauncher-updater (backed up to
# \\192.168.68.9\Backups\edgelauncher-updater-key). Never commit it. The public half is in
# tauri.conf.json (plugins.updater.pubkey); a build signed with another key won't install over this one.
# It is the key TrayLauncher 2.0.x (the old name) was signed with, so those copies update to this.
#
# -Public writes dist-windows\public\EdgeLauncher-Setup-<version>.exe and latest-windows.json.
# publish-github.ps1 also uploads it as TrayLauncher-Setup-<version>.exe for 1.0's own updater.

param([switch]$Install, [switch]$Public, [string]$Notes = '', [string]$Version = '')
$ErrorActionPreference = 'Stop'

$app = Resolve-Path "$PSScriptRoot\.."
$keyDir = Join-Path $env:USERPROFILE '.tauri\edgelauncher-updater'
if (-not (Test-Path "$keyDir\edgelauncher-updater.key")) {
  throw 'Updater key missing: restore it from \\192.168.68.9\Backups\edgelauncher-updater-key'
}

$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
# Rust output stays in src-tauri\target on this disk (not %LOCALAPPDATA%, which Claude's shell virtualises).
Remove-Item Env:CARGO_TARGET_DIR -ErrorAction SilentlyContinue
$env:TAURI_SIGNING_PRIVATE_KEY = "$keyDir\edgelauncher-updater.key"
$env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = (Get-Content "$keyDir\password.txt" -Raw).Trim()

$conf = Get-Content (Join-Path $app 'src-tauri\tauri.conf.json') -Raw | ConvertFrom-Json
if (-not $Version) { $Version = $conf.version }
Write-Host "Edge Launcher $Version$(if ($Public) { ' (public)' })"

$tmp = Join-Path $env:TEMP 'edgelauncher-windows'
New-Item -ItemType Directory -Force $tmp | Out-Null
$extraArgs = @()
if ($Version -ne $conf.version) {
  $extra = Join-Path $tmp 'version.json'
  [IO.File]::WriteAllText($extra, (@{ version = $Version } | ConvertTo-Json))
  $extraArgs = @("--config", $extra)
}

Push-Location $app
try {
  npx tauri build @extraArgs
  if ($LASTEXITCODE -ne 0) { throw "tauri build failed ($LASTEXITCODE)" }
} finally {
  Pop-Location
  Remove-Item Env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD
  Remove-Item Env:TAURI_SIGNING_PRIVATE_KEY
}

$bundle = Join-Path $app 'src-tauri\target\release\bundle\nsis'
$setup = Get-ChildItem $bundle -Filter "*_${Version}_x64-setup.exe" | Select-Object -First 1
if (-not $setup) { throw "no installer for $Version in $bundle" }
$sig = "$($setup.FullName).sig"
if (-not (Test-Path $sig)) { throw 'the installer was not signed' }

$out = Join-Path $app $(if ($Public) { 'dist-windows\public' } else { 'dist-windows' })
New-Item -ItemType Directory -Force $out | Out-Null
$file = "EdgeLauncher-Setup-$Version.exe"
Get-ChildItem $out -Filter '*Launcher-Setup-*.exe' | Remove-Item
Copy-Item $setup.FullName (Join-Path $out $file) -Force
Write-Host "Installer: $out\$file ($([math]::Round((Get-Item (Join-Path $out $file)).Length / 1MB, 1)) MB)"

# Release metadata the updater reads (also written for non-public builds, for local update tests).
$meta = [ordered]@{
  version   = $Version
  notes     = $Notes
  pub_date  = [DateTime]::UtcNow.ToString('yyyy-MM-ddTHH:mm:ssZ')
  platforms = [ordered]@{
    'windows-x86_64' = [ordered]@{
      signature = (Get-Content $sig -Raw).Trim()
      url       = "https://github.com/mversion/edgelauncher/releases/latest/download/$file"
    }
  }
}
[IO.File]::WriteAllText((Join-Path $out 'latest-windows.json'), ($meta | ConvertTo-Json -Depth 5))
Write-Host "Update file: $out\latest-windows.json"
Remove-Item $tmp -Recurse -Force

if ($Install) {
  # /P: passive (progress bar only). Installs for this user, no admin needed.
  Start-Process (Join-Path $out $file) -ArgumentList '/P' -Wait
}
