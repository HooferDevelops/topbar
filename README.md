# Topbar

**[Download Topbar for Windows 11 (x64)](https://win-topbar.hoofer.dev/topbar.exe)**

A Windows taskbar replacement that docks to any edge of the screen. Status pills sit on either side of an island that opens into panels. Written in Rust on Direct2D and DirectComposition, without a web view.

![Topbar with the launcher calculating 18% of 240](assets/screenshots/launcher.png)

<p align="center">
  <img src="assets/screenshots/quick-settings.png" width="48%" alt="Quick settings and per-app audio controls">
  <img src="assets/screenshots/weather.png" width="48%" alt="Hourly weather conditions and the weekly forecast">
</p>

## Build

You need current stable [Rust](https://rustup.rs) and the MSVC build tools ("Desktop development with C++").

    cargo build --release
    target\release\topbar.exe

Topbar is a single exe. Put it where it can stay before turning on *Start with Windows*. The first start opens the settings.

The icon is drawn by `cargo run --example icon`.

## Updates

Release builds from the [GitHub Actions and Portainer pipeline](deploy/README.md) check for signed updates. Install the first verified `topbar.exe` in a private, writable folder on a local drive, such as `%LOCALAPPDATA%\Topbar`. An existing portable copy needs this one manual upgrade. Keep the same path to preserve Start with Windows.

Use **Settings → About** to turn off automatic updates or check now. When a release is ready, restart Topbar to use it. The bar keeps running until you choose to restart. The previous executable stays beside it as `topbar.exe.previous`. Ordinary local builds have no update server configured.

## Use

In **Settings → General**, choose **Bar position** to dock at the top, bottom, left or right. Sidebars stack the two groups above and below the island. Panels open toward the desktop.

Use **Center on** to keep the **Island**, the **Whole bar** or a particular pill in the middle. Choose **Apps** to center the Windows logo and app icons together. If space is tight, the bar uses compact pills and shifts just enough to keep the controls in reach. When a selected pill is hidden, the island takes its place until the pill returns.

| | |
|---|---|
| Swipe inward from the selected edge or hold there briefly | Reveal Topbar on its display |
| Swipe toward the edge on a pill, the island or a panel header | Close open panels and menus, then hide the bar unless pinned |
| Slide a finger up or down in a list | Scroll |
| Tap or click the island | Dashboard, or whatever is playing, ringing or running |
| Tap or click a pill | Its panel |
| Press and hold or right-click a pill or the island | Settings, Edit bar, Restart, Quit |
| Right-click a running app | *Close* or *Close all* requests a normal close. *End task* force-quits the app without prompting to save. |
| `Alt+Space` | Launcher; the shortcut can be changed, or be the Windows key |
| `Esc` | Back, close |
| `Up` `Down` `Enter` | Move through lists and menus |
| `Ctrl+Enter` in the launcher | Run as administrator |

While media is playing, drag the slider beside the track title or scroll over it to change Windows output volume. Click the speaker to mute. Click the waveform on any edge to open the larger slider. In that popup or the Media panel, use `Up` and `Down` to adjust volume or `M` to mute.

On a touchscreen, start at the selected edge, away from the mouse pointer. A short swipe inward works at any speed. Lift your finger, then tap a control. The bar stays visible for at least five seconds and follows longer Windows notification timeouts. Each touch gives you more time.

Swipe back toward the edge to dismiss the bar immediately. In **Auto** mode this also works on a clear desktop when touch reveal is enabled. In **Always** mode the panels close and the bar stays visible, except when set to hide in fullscreen. Swipes that start in a scrollable list keep scrolling that list.

Under **Settings → General**, turn off **Swipe or hold at bar edge** to leave the edge free for other apps. To keep the bar in reach without a gesture, set **Show bar** to **Always** and turn off **Hide in fullscreen**.

*Edit bar*: drag pills to reorder them or to move them across, `x` hides one, `+` brings one back. The same can be done under Settings, Bar.

Panels: Dashboard, Launcher, Calendar, Todo, Notifications, Stash, Layouts, Timer, Focus, Quick, Settings, Wallpaper, System, Weather, Github, Ai, Media, Clocks, Tray.

### AI limits

The pill shows the percentage used for each provider. The outer ring tracks the weekly or monthly limit and the inner ring tracks the session. With only one reported limit, the ring and percentage refer to that limit. A dash means the percentage is unavailable. Token counts appear with units in the panel.

When a weekly or monthly reset time is available, each chunk of the remaining ring covers one calendar day. Green shows how much more you can use today at an even pace. Hover over a gray chunk in the panel to check another day. These amounts are percentages of the full allowance. They adjust as you use it, with partial days prorated up to midnight or the reset time.

#### Claude Desktop

Turn on **Settings → Accounts → Claude Desktop sync**. If **Sign in** appears, use the same account as Desktop in Claude’s own sign-in window. Desktop and its bundled command-line runtime can have separate logins. Topbar checks the workspace when Desktop exposes it. **Other account** means the workspaces differ. Signing in here updates the local Claude Code login too.

Topbar uses an Anthropic-signed Windows runtime from Claude Desktop or the native Claude Code installer. If you see **Update Claude**, update Desktop and open its Code tab to install the runtime, or update Claude Code. The runtime must support the `get_usage` control request. Topbar requests plan usage without a chat prompt, tools, or a saved chat. It keeps the returned percentages and reset times in memory. The sync time appears in the panel. Topbar checks at startup, every five minutes, and on opening the panel after a minute. If a check fails it waits 15 minutes before automatic retry. Turning off sync stops these checks and leaves Claude signed in.

#### Claude Code status line

For a local alternative, leave Desktop sync off, choose **Settings → Accounts → Claude Code status line → Connect** and confirm the change. Topbar uses its current executable path. If you already have a status line, Topbar saves it in `claude-status-backup.json` before replacing it. **Disconnect** restores it. Limits appear when Claude Code next reports them. With a configured Claude budget, `~` marks a session estimate. Codex limits come from local session logs.

### Custom widgets

Open **Settings → Mods → Docs** to find the local guides, examples and Rust SDK. Open the Mods folder itself in Codex to use the bundled `AGENTS.md` instructions for building, testing and installing widgets. Updated releases refresh bundled files while preserving local edits.

For custom drawing, input and background work, see the [native Rust plugin SDK](plugin-sdk/README.md). Scaffold a widget with `./plugin-sdk/new.ps1 my_widget` or adapt [Game stats](examples/plugins/game_stats/src/lib.rs). Install only trusted DLLs. They run inside Topbar.

In **Settings → Mods**, install a JSON widget or a trusted DLL, enable it with the switch and click its row to configure it. Try **Vitals** or **Tasks** under Examples. Replacing a file in the installed folder reloads it immediately. Use **Reload** for a manual refresh. See the [widget guide for authors and agents](MODS.md) for templates, live data and simulation, or start with [Vitals](examples/mods/vitals.json).

### Command line

| | |
|---|---|
| `topbar` | Start |
| `topbar --open PANEL` | Open a panel in the running bar, by a name from the list above |
| `topbar --quit` | Quit the running bar |
| `topbar --new-mod NAME` | Create a starter widget in the mods folder |
| `topbar --check-mod FILE.json` | Validate a widget and its companion data |
| `topbar --install-plugin FILE.dll` | Install a trusted native Rust widget |
| `topbar --update-plugin FILE.dll` | Replace the installed DLL and hot reload it |
| `topbar --restore` | Show the Windows taskbar again |
| `topbar --claude-status` | Status line for Claude Code; gives the bar exact limits |
| `topbar sim "SCRIPT"` | Draw the interface with sample data into PNG files, without opening a window; the commands are in `src/sim.rs` |

For manual Claude Code setup, set the following in `settings.json`:

    "statusLine": { "type": "command", "command": "C:/path/to/topbar.exe --claude-status" }

## Something is wrong

- No taskbar: `topbar --restore`. Without a terminal, press `Ctrl+Shift+Esc`, choose *Run new task* and enter the path with `--restore`.
- The bar hangs: end `topbar.exe` in Task Manager. The taskbar comes back by itself.
- Bad settings: quit, then rename `config.toml` in the data folder. `config.toml.bak` holds the last file that could not be read in full.
- Anything else: `topbar.log` in the data folder.

To uninstall, disconnect the Claude Code status line if connected, turn off *Start with Windows* and *Hide taskbar*, quit, and delete the exe and the data folder.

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
| `edge` | `"top"` | `"top"`, `"bottom"`, `"left"` or `"right"` |
| `center` | `"island"` | `"island"`, `"bar"` for the visible group as a whole, or a pill ID such as `"apps"` |
| `left` | `["ram", "cpu", "ai", "\|", "status"]` | Pills left of or above the island, outermost first. `"\|"` is a gap |
| `right` | `["apps", "\|", "wallpaper", "github", "clocks", "\|", "tray", "quick"]` | Pills right of or below the island, innermost first |
| `font` | `""` | Font family; empty is Segoe UI |
| `scale` | `1.0` | 0.5 to 3, on top of the display scale |
| `style` | `"glass"` | Or `"solid"`. Over a full-screen app, glass pauses screen capture and the bar uses solid backgrounds |
| `tint` | `0.2` | How dark glass is, 0 to 1 |
| `in_screenshots` | `false` | Glass bends the live screen, which only works if the bar is left out of screenshots and recordings. `true` keeps it in them and puts the wallpaper behind the glass |
| `opacity` | `0.94` | Of the solid style, 0.2 to 1 |
| `accent` | `"wallpaper"` | Or a colour, `"#b8402a"` |
| `time_24h` | from Windows | |
| `celsius` | from Windows | |
| `week_start` | from Windows | 0 Sunday, 1 Monday |
| `monitor` | `0` | 0 is the main display |
| `show` | `"auto"` | `"auto"` hides the bar while a window is in its place, `"always"` keeps it, `"hover"` hides it until needed. Rest the mouse at the selected edge near the bar to reveal it |
| `touch_reveal` | `true` | Swipe inward or hold along the selected edge of the touchscreen to reveal a hidden bar |
| `reserve_space` | `true` | Keep maximised windows clear of the bar when `show = "always"` |
| `hide_taskbar` | `false` | |
| `tray` | `true` | Show other programs' tray icons |
| `hide_in_fullscreen` | `true` | Only with `show = "always"` |
| `autostart` | `false` | Start with Windows |
| `auto_update` | `true` | Check and install signed updates in configured release builds |
| `win_key` | `false` | The Windows key alone opens the launcher even when the bar is hidden. Shortcuts like Win+E still work |
| `hotkey` | `"alt+space"` | Launcher shortcut |
| `name` | `""` | For the greeting; empty is the account name |
| `weather.city` | `""` | Empty uses the Windows location |
| `github.user` | `""` | |
| `github.token` | | Moved to `github.key` and removed when found here |
| `ai.claude`, `ai.codex` | `true` | |
| `ai.claude_desktop` | `false` | Fetch Claude plan limits through the signed Claude runtime when Claude is enabled |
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

There is no telemetry or account requirement. Notifications, windows, files and todos stay on the computer. These are the connections Topbar makes.

| To | Sent | When |
|---|---|---|
| `api.open-meteo.com`, `geocoding-api.open-meteo.com` | The city, or the position from Windows | A city is set, or Windows location is on |
| `github.com`, or `api.github.com` with a token | The user name, and the token | A GitHub user is set |
| The hosts of your calendar links | The link | A link is added |
| Update host embedded in the release | HTTPS requests for `latest.json` and, for newer releases, `topbar.exe`. No account or installed version is sent. | When enabled, shortly after startup, every six hours and on Check now |

Web searches open in your browser. Voice search uses Windows speech recognition, which may send audio to Microsoft, depending on your Windows privacy settings. AI usage comes from local logs and optional Claude Code status reports. If you enable Claude Desktop sync, Claude contacts Anthropic for plan usage. Claude handles authentication. Topbar does not read Claude credentials or browser cookies.

Calendar links are stored as plain text in `config.toml`. Anyone who has one can read that calendar, so do not share the file.
