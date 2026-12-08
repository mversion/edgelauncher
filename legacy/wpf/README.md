# TrayLauncher 1.0 (WPF)

The original TrayLauncher, released as 1.0.0 (tag `v1.0.0`) and replaced by the Tauri app in
`app/` from 2.0.0. Kept for reference; it isn't built or released any more.

It needs the .NET 10 SDK: `dotnet build -c Release` in this folder. `build.ps1` made the
self-contained Inno Setup installer. The 2.0 installer quits and removes an installed 1.0 and
reads its `config.json` unchanged.
