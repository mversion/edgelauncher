# TrayLauncher

Push your mouse into a corner of any monitor and your shortcuts are there.

TrayLauncher is a small launcher for Windows 10 and 11. A Fluent-style flyout of grouped
shortcuts opens from a **hot corner** on any screen, or from its icon in the notification area.
It launches apps, folders and web pages, sends hotkeys and text, controls media, switches
Home Assistant devices, and can take over the buttons from an Elgato Stream Deck.

Download the installer from [Releases](https://github.com/mversion/traylauncher/releases) or
[mversion.com/apps/traylauncher](https://mversion.com/apps/traylauncher/). It installs for the
current user (no admin prompt) and keeps itself up to date from the latest release.

## Hot corners

Rest the pointer in a corner of a monitor for a moment and the flyout opens right there: above
the taskbar for a bottom corner, hanging down from a top one. Every monitor can have its own
corners (`...` > Hot corners > the monitor > Top left, Top right, Bottom left, Bottom right).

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
  match, Esc closes. `...` > "Open when hovering the tray icon" makes hovering open it too.
- Drag tiles to reorder them, drag between groups, or onto Pinned to pin. Esc during a drag cancels.
- With the pin on, drag files, shortcuts or links in from Explorer or a browser.
- Right-click a tile for the app's own jump list (the same tasks and recent items Windows shows when
  you right-click it in Start), plus run as administrator, open file location, window position,
  pin, move, edit and remove.
- **Window position:** open the app, put its window where you want it, then right-click its tile >
  Window position > Save. From then on the launcher puts that window back there each time it
  starts it, even for apps that share one process (two Chrome `--app` windows, for example).
- **Style** (Fluent, Glass, Material, Mono) and **Theme** (System, Light, Dark, plus Midnight,
  Graphite, Forest, Plum, Nord, Ink, Paper, Mint) are chosen separately under `...`.
- Store apps are added with the target `shell:AppsFolder\<AppID>`; `Get-StartApps` in PowerShell
  lists the IDs.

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

### Home Assistant sign-in

Home Assistant tiles sign in with a credential file: the user name is your Home Assistant address
and the password is a long-lived access token (your profile page in Home Assistant > Security).

```powershell
Get-Credential | Export-Clixml "$env:USERPROFILE\.traylauncher\home-assistant.xml"
```

Enter for example `https://homeassistant.local:8123` as the user name and the token as the
password. Windows encrypts it for your account only. To use a file somewhere else, set
`HomeAssistantCredential` in `config.json`.

## Stream Deck import

`...` > Import from Stream Deck reads your Stream Deck profiles. Open, Website, Text, Hotkey,
Hotkey Switch, Multimedia, BarRaider Advanced Launcher and Super Macro (and Toggle), Volume
Controller up/down/mute and the lostdomain Zoom actions become tiles that run without Stream Deck,
with their key images. Other plugin actions are listed but can't run outside Stream Deck.
Importing again skips buttons already imported.

## Files

Settings live in `%USERPROFILE%\.traylauncher`: `config.json` (safe to edit while the app is
closed), imported `icons\`, `error.log` and `startup.log`. They're deliberately not in AppData:
a program started from a Microsoft Store app gets a private copy of AppData, so settings saved
there by one copy wouldn't be seen by another.

## Building

Needs the .NET 10 SDK. `dotnet build -c Release` builds `bin\Release\net10.0-windows\TrayLauncher.exe`.
`build.ps1` makes the self-contained installer in `installer\` (also needs Inno Setup 6:
`winget install JRSoftware.InnoSetup`).

Switches for testing: `--open` opens it pinned open, `--style X --theme Y` previews a look without
saving it, `--corner N` opens it at the Nth hot corner, `--run "Tile name"` runs tiles at start,
`--data <folder>` runs a separate copy on another set of tiles, `--quit` closes the running copy.
`tools\` has the screenshot scripts used while building it.
