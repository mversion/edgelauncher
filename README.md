# Edge Launcher

Push your mouse into a corner of any monitor and your shortcuts are there.

Edge Launcher is a small launcher for Windows 10 and 11. A Fluent-style flyout of grouped
shortcuts opens from a **hot corner** on any screen, or from its icon in the notification area.
It launches apps, folders and web pages, sends hotkeys and text, controls media, switches
Home Assistant devices, and can take over the buttons from an Elgato Stream Deck.

Download the installer from [Releases](https://github.com/mversion/edgelauncher/releases) or
[mversion.com/apps/edgelauncher](https://mversion.com/apps/edgelauncher/). It's about 2 MB,
installs for the current user (no admin prompt) and keeps itself up to date from the latest release.

Up to 2.0.1 it was called **TrayLauncher**. 2.1 is the same app renamed: it installs over
TrayLauncher (1.0 or 2.0), takes over its Installed apps entry and sign-in entry, and copies your tiles,
corners and settings to the new folder. **2.0** was a rewrite in Rust and Tauri with a settings
window for everything; the 1.0 WPF code is in [`legacy/wpf`](legacy/wpf) (tag `v1.0.0`).

## Hot corners

Rest the pointer in a corner of a monitor for a moment and the flyout opens right there: above
the taskbar for a bottom corner, hanging down from a top one. Every monitor can have its own
corners: Settings > Hot corners draws your monitors to scale, and clicking a corner turns it on
or off (also under `...` > Hot corners).

- A new install turns on the bottom-right corner of every monitor.
- The trigger is the last 40 px along the top or bottom edge at that end, not a tiny square, so it
  still works where a monitor's side edge runs into the next screen and the pointer won't stop.
- Monitors are remembered by their model ID, so rearranging displays or rebooting keeps the corners.
- Nothing happens while a full-screen app or game covers that monitor.
- Move away and it closes; the pin in its header keeps it open.

Windows only gives the main taskbar a notification area, so hot corners are also how the
launcher reaches your other screens.

## Using it

- Click the tray icon to open it with the search box ready: type to filter, Enter runs the first
  match, Esc closes. Settings > General > "Open when the pointer rests on the tray icon" makes
  hovering open it too.
- Drag tiles to reorder them, drag between groups, or onto Pinned to pin. Esc during a drag cancels.
- With the pin on, drag files, shortcuts or links in from Explorer or a browser.
- Right-click a tile for the app's own jump list (the same tasks and recent items Windows shows when
  you right-click it in Start), plus run as administrator, open file location, window position,
  pin, move, edit and remove.
- **Window position:** open the app, put its window where you want it, then right-click its tile >
  Window position > Save. From then on the launcher puts that window back there each time it
  starts it, even for apps that share one process (two Chrome `--app` windows, for example).
- **Style** (Fluent, Glass, Material, Mono) and **Theme** (System, Light, Dark, plus Midnight,
  Graphite, Forest, Plum, Nord, Ink, Paper, Mint) are chosen separately in Settings > Look.
- Store apps are added with the target `shell:AppsFolder\<AppID>`; `Get-StartApps` in PowerShell
  lists the IDs.

## Settings

`...` > Settings (or the tray icon's menu) opens one window with General, Look, Hot corners,
Tiles, Stream Deck import, Home Assistant, and Updates and about. Changes apply straight away.
Settings > Tiles lists every group and tile; pick one to edit its name, what it does, its icon
and its group.

## Item types

| Type | Target |
| --- | --- |
| App | exe, shortcut, document or folder |
| Url | web address |
| Hotkey | `Ctrl+Shift+Esc`, several separated by `;` |
| HotkeySwitch | two chords, alternating on each press |
| Text | typed into the window you were using |
| Macro / MacroToggle | BarRaider Super Macro syntax: `{{Ctrl}{c}}`, `{{Enter}}`, `{{pause:200}}`, plain text |
| Media | PlayPause, Next, Previous, Stop, VolumeUp, VolumeDown, Mute |
| Zoom | Mute, Video, Share, Leave, Focus (focuses the meeting, sends Zoom's shortcut) |
| HomeAssistant | entity id such as `switch.office_pc`. Click turns it on, or off after asking; a dot shows its state (green on, grey off, amber unreachable) |

Keyboard actions go to the window that had focus before the flyout opened. Windows doesn't let a
normal program send keys to one running as administrator.

### Home Assistant

Settings > Home Assistant: enter your Home Assistant address and a long-lived access token (your
profile page in Home Assistant > Security), press Test, then Save. The token is stored in
`config.json` encrypted for your Windows account (DPAPI) and is only sent to that address.

A PowerShell credential file still works, as in 1.0 (user name = the address, password = the token):

```powershell
Get-Credential | Export-Clixml "$env:USERPROFILE\.edgelauncher\home-assistant.xml"
```

To use a file somewhere else, set `HomeAssistantCredential` in `config.json`.

## Stream Deck import

Settings > Stream Deck import reads your Stream Deck profiles. Open, Website, Text, Hotkey,
Hotkey Switch, Multimedia, BarRaider Advanced Launcher and Super Macro (and Toggle), Volume
Controller up/down/mute and the lostdomain Zoom actions become tiles that run without Stream Deck,
with their key images. Other plugin actions are listed but can't run outside Stream Deck.
Importing again skips buttons already imported.

## Updates

Once a day Edge Launcher checks the latest GitHub release. When there's a newer one it's at the top
of the `...` menu and in Settings > Updates and about; nothing installs until you click. The
installer is signed, and the app checks the signature against the public key built into it
before running it. Your tiles and settings stay.

## Files

Settings live in `%USERPROFILE%\.edgelauncher`: `config.json` (safe to edit while the app is
closed), imported `icons\`, `error.log` and `startup.log`. They're deliberately not in AppData:
a program started from a Microsoft Store app gets a private copy of AppData, so settings saved
there by one copy wouldn't be seen by another. TrayLauncher's `%USERPROFILE%\.traylauncher` is
copied on the first start and left as it was, as a backup.

## Building

The app is in `app/`: SvelteKit (Svelte 5) for the flyout and settings window, Rust and Tauri 2
for everything Windows. Needs Node 20+ and Rust (stable, MSVC).

```powershell
cd app
npm install
npm run tauri dev                                   # run it
pwsh -File scripts\build-windows.ps1                 # NSIS installer in dist-windows
pwsh -File scripts\build-windows.ps1 -Public -Notes "What changed"
pwsh -File scripts\publish-github.ps1                # GitHub release with the installer and latest-windows.json
```

Release builds are signed for the updater with a private key that isn't in this repository; a
build signed with another key won't install over a released copy through the updater.

Switches for testing: `--open` opens it pinned open, `--style X --theme Y` previews a look without
saving it, `--corner N` opens it at the Nth hot corner, `--run "Tile name"` runs tiles at start,
`--settings [section]` opens the settings window (`--accent #rrggbb` fixes its accent colour for screenshots), `--data <folder>` runs a separate copy on
another set of tiles, `--bench N` times corner-to-flyout, `--quit` closes the running copy.
`tools\` has the measuring and screenshot scripts used while building it.
