# Publish the public Windows build as a GitHub release (github.com/mversion/edgelauncher).
#
#   pwsh -File scripts\build-windows.ps1 -Public -Notes "What changed"
#   pwsh -File scripts\publish-github.ps1 [-Draft]
#
# Uploads dist-windows\public\EdgeLauncher-Setup-<version>.exe and latest-windows.json.
# Installed copies of 2.x check
# https://github.com/mversion/edgelauncher/releases/latest/download/latest-windows.json
# (TrayLauncher 2.0.x asks the old repo address, which GitHub redirects since the rename).
# Copies of 1.0 read the latest release through the GitHub API and pick TrayLauncher-Setup-*.exe,
# so the same installer is uploaded under that name too.
# A draft is invisible to all of them until it is published.
#
# gh's active account here is the work one: the mversion token is used for these commands only.

param([switch]$Draft)
$ErrorActionPreference = 'Stop'

$app = Resolve-Path "$PSScriptRoot\.."
$dir = Join-Path $app 'dist-windows\public'
$json = Join-Path $dir 'latest-windows.json'
if (-not (Test-Path $json)) { throw 'Nothing to publish: build with build-windows.ps1 -Public first.' }
$meta = Get-Content $json -Raw | ConvertFrom-Json
$setup = Join-Path $dir "EdgeLauncher-Setup-$($meta.version).exe"
if (-not (Test-Path $setup)) { throw "Missing $setup" }

$legacyDir = Join-Path $env:TEMP 'edgelauncher-legacy-asset'
New-Item -ItemType Directory -Force $legacyDir | Out-Null
$legacy = Join-Path $legacyDir "TrayLauncher-Setup-$($meta.version).exe"
Copy-Item $setup $legacy -Force

$tag = "v$($meta.version)"
$body = @"
$($meta.notes)

**Install:** download ``EdgeLauncher-Setup-$($meta.version).exe`` and run it (installs for you, no admin needed). It replaces TrayLauncher (the earlier name) if you have it, and keeps your tiles and settings.

After that Edge Launcher updates itself. ``TrayLauncher-Setup-$($meta.version).exe`` is the same installer, for TrayLauncher 1.0's updater.
"@
$notesFile = Join-Path $env:TEMP 'edgelauncher-release-notes.md'
[IO.File]::WriteAllText($notesFile, $body.Trim())

$env:GH_TOKEN = gh auth token --user mversion
try {
  $flags = @('--repo', 'mversion/edgelauncher', '--title', "Edge Launcher $($meta.version)", '--notes-file', $notesFile)
  if ($Draft) { $flags += '--draft' }
  gh release create $tag @flags $setup $json $legacy
  if ($LASTEXITCODE -ne 0) { throw 'gh release create failed' }
} finally {
  Remove-Item Env:GH_TOKEN
  Remove-Item $notesFile -ErrorAction SilentlyContinue
  Remove-Item $legacyDir -Recurse -Force -ErrorAction SilentlyContinue
}
Write-Host "Published $tag$(if ($Draft) { ' (draft)' })"
