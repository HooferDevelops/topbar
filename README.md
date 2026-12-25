# Topbar

A top bar for Windows that can stand in for the taskbar: status pills on both sides, and an island in the middle that opens into panels. Written in Rust on Direct2D and DirectComposition, without a web view.

For Windows 11.

## Build

You need current stable [Rust](https://rustup.rs) and the MSVC build tools ("Desktop development with C++").

    cargo build --release
    target\release\topbar.exe

Topbar is a single exe. Put it where it can stay before turning on *Start with Windows*. The first start opens the settings.

The icon is drawn by `cargo run --example icon`.

## Use

| | |
|---|---|
| Click the island | Dashboard, or whatever is playing, ringing or running |
| Click a pill | Its panel |
| Right-click a pill or the island | Settings, Edit bar, Restart, Quit |
| `Alt+Space` | Launcher; the shortcut can be changed, or be the Windows key |
| `Esc` | Back, close |
| `Up` `Down` `Enter` | Move through lists and menus |
| `Ctrl+Enter` in the launcher | Run as administrator |

*Edit bar*: drag pills to reorder them or to move them across, `x` hides one, `+` brings one back. The same can be done under Settings, Bar.

Panels: Dashboard, Launcher, Calendar, Todo, Notifications, Stash, Layouts, Timer, Focus, Quick, Settings, Wallpaper, System, Weather, Github, Ai, Media, Clocks, Tray.

### Command line

| | |
|---|---|
| `topbar` | Start |
| `topbar --open PANEL` | Open a panel in the running bar, by a name from the list above |
| `topbar --quit` | Quit the running bar |
| `topbar --restore` | Show the Windows taskbar again |
| `topbar --claude-status` | Status line for Claude Code; gives the bar exact limits |
| `topbar sim "SCRIPT"` | Draw the interface with sample data into PNG files, without opening a window; the commands are in `src/sim.rs` |

For exact Claude limits, add to Claude Code's `settings.json`:

    "statusLine": { "type": "command", "command": "C:/path/to/topbar.exe --claude-status" }

## Something is wrong

- No taskbar: `topbar --restore`. Without a terminal, press `Ctrl+Shift+Esc`, choose *Run new task* and enter the path with `--restore`.
- The bar hangs: end `topbar.exe` in Task Manager. The taskbar comes back by itself.
- Bad settings: quit, then rename `config.toml` in the data folder. `config.toml.bak` holds the last file that could not be read in full.
- Anything else: `topbar.log` in the data folder.

To uninstall, turn off *Start with Windows* and *Hide taskbar*, quit, and delete the exe and the data folder.

## Data folder

`%USERPROFILE%\.topbar`, or the folder named by the environment variable `TOPBAR_HOME`.

| | |
|---|---|
| `config.toml` | Settings |
| `config.toml.bak` | Settings before a repair |
| `github.key` | GitHub token, encrypted for your Windows account |
| `*.json` | Todos, events, timers, stash, layouts, launch counts and caches |
| `topbar.log` | Errors |

## Settings file

Everything is in the Settings panel. Edits to `config.toml` apply as soon as it is saved; comments and unknown keys are kept, and a value that makes no sense is skipped.

| Key | Default | |
|---|---|---|
| `left` | `["ram", "cpu", "ai", "\|", "status"]` | Pills left of the island, outermost first; `"\|"` is a gap |
| `right` | `["apps", "\|", "wallpaper", "github", "clocks", "\|", "tray", "quick"]` | Pills right of the island, innermost first |
| `font` | `""` | Font family; empty is Segoe UI |
| `scale` | `1.0` | 0.5 to 3, on top of the display scale |
| `style` | `"glass"` | Or `"solid"` |
| `tint` | `0.2` | How dark glass is, 0 to 1 |
| `in_screenshots` | `false` | Glass bends the live screen, which only works if the bar is left out of screenshots and recordings. `true` keeps it in them and puts the wallpaper behind the glass |
| `opacity` | `0.94` | Of the solid style, 0.2 to 1 |
| `accent` | `"wallpaper"` | Or a colour, `"#b8402a"` |
| `time_24h` | from Windows | |
| `celsius` | from Windows | |
| `week_start` | from Windows | 0 Sunday, 1 Monday |
| `monitor` | `0` | 0 is the main display |
| `show` | `"auto"` | `"auto"` hides the bar while a window is in its place, `"always"` keeps it, `"hover"` hides it all the time. Touching the top edge of the screen in the middle brings a hidden bar back |
| `reserve_space` | `true` | Keep windows below the bar; only with `show = "always"` |
| `hide_taskbar` | `false` | |
| `tray` | `true` | Show other programs' tray icons |
| `hide_in_fullscreen` | `true` | Only with `show = "always"` |
| `autostart` | `false` | Start with Windows |
| `win_key` | `false` | The Windows key opens the launcher |
| `hotkey` | `"alt+space"` | Launcher shortcut |
| `name` | `""` | For the greeting; empty is the account name |
| `weather.city` | `""` | Empty uses the Windows location |
| `github.user` | `""` | |
| `github.token` | | Moved to `github.key` and removed when found here |
| `ai.claude`, `ai.codex` | `true` | |
| `ai.claude_budget` | `0` | Tokens per 5 hours, for an estimate; 0 is automatic |
| `calendar.ics` | `[]` | iCal links |
| `clocks` | `[]` | `{ label = "London", zone = "Europe/London" }` |
| `notifications.popups` | `true` | |
| `notifications.codes` | `true` | Show login codes in the island |
| `notifications.copy_codes` | `false` | Copy them as they arrive |
| `notifications.muted_apps` | `[]` | |
| `launcher.pinned` | `[]` | App ids or paths, shared with the bar |
| `launcher.search_url` | Google | `%s` is the query |
| `launcher.search_name` | `"Google"` | |
| `launcher.files` | `true` | Find files |
| `focus.work_min`, `focus.break_min` | `25`, `5` | |
| `focus.rounds` | `4` | |
| `focus.mute_notifications` | `true` | |
| `wallpaper.folder` | `""` | Empty is Pictures |

## Privacy

There is no telemetry, no account and no update check. Notifications, windows, files and todos stay on the computer. These are all the connections Topbar makes:

| To | Sent | When |
|---|---|---|
| `api.open-meteo.com`, `geocoding-api.open-meteo.com` | The city, or the position from Windows | A city is set, or Windows location is on |
| `github.com`, or `api.github.com` with a token | The user name, and the token | A GitHub user is set |
| The hosts of your calendar links | The link | A link is added |

Web searches open in your browser. Voice search uses Windows speech recognition, which may send audio to Microsoft, depending on your Windows privacy settings. AI usage is read from the local logs of the tools.

Calendar links are stored as plain text in `config.toml`. Anyone who has one can read that calendar, so do not share the file.
