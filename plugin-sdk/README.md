# Native Topbar widgets

A Rust `cdylib` can use any Rust dependency, draw a pill and a custom center island panel, handle input and wake the bar from a worker. Topbar renders everything through Direct2D. The SDK has no dependencies. No plugin runtime or separate process is started.

**Only install DLLs you trust.** Plugins execute in the Topbar process with your permissions. A faulty plugin can stall or crash the entire bar. The simulator also runs native code when given a `plugin` command. Review the source and dependencies before building or running one.

## Make a widget

Open **Settings → Mods → Docs** and start PowerShell in the folder containing `MODS.md` and `plugin-sdk`. You can also use the repository root. Keep Topbar running, or set `$bar` to the full path of your executable. Install Rust and the Windows build tools before compiling plugins. Use a unique lowercase Rust crate name with underscores.

```powershell
$bar = (Get-Process -Name topbar | Select-Object -First 1).Path
New-Item -ItemType Directory -Force -Path shots | Out-Null
.\plugin-sdk\new.ps1 my_widget
cargo build --manifest-path examples/plugins/my_widget/Cargo.toml --release --target-dir target/plugins
if ($LASTEXITCODE) { throw 'Plugin build failed' }
& $bar sim 'plugin target/plugins/release/my_widget.dll; media off; wait 1; shot shots/mine.png 0 0 1920 96; rest 2' | Out-String
```

Edit `examples/plugins/my_widget/src/lib.rs`. The starter switches between CPU and memory. For custom data, see [Game stats](../examples/plugins/game_stats/src/lib.rs). Change the name and icon, choose a width, and draw with the methods in [the SDK](src/lib.rs). You only need to rebuild the DLL when changing a plugin.

The simulator opens a fresh process each time. Read the coordinates from the preview and try `click X Y; wait 0.6; shot shots/details.png; key enter; wait 0.6`. Keep demo mode deterministic. A quiet widget should report `rest: {}` with media off.

## Install and recover

```powershell
& $bar --install-plugin target/plugins/release/my_widget.dll | Out-String
```

This copies a new DLL to the `native` subfolder of **Settings → Mods → Folder**. You can also copy the DLL there yourself. The default path is `%USERPROFILE%\.topbar\mods\native`, or `$env:TOPBAR_HOME\mods\native`. Topbar watches this folder and picks up new plugins. The file name controls the saved position. Keep it stable and use **Edit bar** to move or hide the pill.

You can also use **Settings → Mods → Install…** to select a trusted DLL. Click the row to configure it. The switch enables or disables the widget and preserves its position. A disabled plugin is skipped on startup. **Hidden** keeps an enabled widget out of the layout.

### Hot reload

Rebuild the plugin and replace the installed DLL with the same filename. The watcher picks up the change automatically. **Reload** rescans the folder and resets current SDK widgets. For a command-line update, use the same PowerShell session.

```powershell
cargo build --manifest-path examples/plugins/my_widget/Cargo.toml --release --target-dir target/plugins
if ($LASTEXITCODE) { throw 'Plugin build failed' }
& $bar --update-plugin target/plugins/release/my_widget.dll | Out-String
```

Each different build runs from a private copy. The old DLL remains mapped until process exit so outstanding callbacks can finish. Reloading identical bytes reuses the mapping. Repeated changes to the binary can grow memory use during development. When a candidate fails validation, the previous working widget stays active. A direct file replacement can leave a bad DLL on disk, so correct it before the next launch.

The SDK drops the widget instance on the UI thread when the widget is disabled, removed, replaced or manually reloaded. Signal long-running workers to stop in `Drop`. Never join a worker on the UI thread. The host cannot forcibly stop native threads. A v1 plugin can hot swap to a new binary but lacks a reset callback and custom fields.

### Settings

Declare up to 12 fields in your `impl Widget` block. The host renders and validates the controls. Each field has a stable lowercase key, a label and a default.

```rust
const SETTINGS: &'static [topbar_sdk::Setting] = &[
    topbar_sdk::Setting::text("title", "Title", "Pulse"),
    topbar_sdk::Setting::number("interval", "Refresh (seconds)", "120", 30, 3600),
    topbar_sdk::Setting::toggle("meter", "Show meter", true),
];
```

Read values during rendering with `ui.setting("title")`, `ui.setting("interval").parse::<u64>()` and `ui.setting("meter") == "true"`. Applied settings are strings in `config.toml` and update on the next frame. Use these fields only for non-secret values. Text accepts up to 128 single-line characters. Numeric fields are unsigned integers with inclusive limits. When a value changes, update worker state as needed.

### Recovery

To recover from a faulty DLL, close Topbar and launch with native plugins disabled.

```powershell
$env:TOPBAR_NO_PLUGINS = '1'
& $bar
```

Delete or move the faulty DLL while Topbar is stopped. Close the recovery instance and run `Remove-Item Env:TOPBAR_NO_PLUGINS` in this shell before restarting normally. JSON widgets continue to load in recovery mode.

## Drawing and background work

- Implement `Widget` and `Default`, then call `topbar_sdk::export!(MyWidget)` once. This SDK exports `topbar_widget_v3`. Topbar also accepts v1 and v2 DLLs. Use the SDK shipped with your executable and build for the same Windows architecture.
- Choose a name of 1–26 characters, a [supported icon](../MODS.md) and a width of 32–512. Set `const PANEL: [f32; 2]` to a size from 120×48 to 680×720 and implement `fn panel(&mut self, ui: &Ui)` for details. Omit both for a display-only pill.
- Leave the pill click to Topbar. The center island expands into your panel and handles glass, focus, Escape, outside clicks and a second click on the pill. Use `ui.close()` to dismiss it after an action. Existing DLLs and older source using `POPUP` and `popup` also open in the center island.
- `Ui` coordinates are local logical pixels. Rectangles use `[x, y, width, height]`. The pill is 34 tall. Use `ui.theme()` for RGBA colors, `icon`, `text`, `fill`, `line`, `progress`, `spring` and `button`. Use stable numeric IDs per spring and button. Pair buttons with a keyboard path using `ui.key(13)` for Enter. Call `ui.close()` to dismiss.
- Keep `Default`, `pill` and `panel` fast. Read immutable data or try a channel without blocking. Do file, network and expensive work on a worker. Set timeouts, bound response size and allow one request at a time. Send the new value through a channel and invoke the function from `ui.waker()`. Never retain a frame or UI reference. Use `ui.time()` and `ui.repaint_after(seconds)` for scheduling. Avoid continuous redraw loops.
- In `ui.demo()`, return sample data before touching files, credentials, environment or the network. Never embed credentials in the DLL, config examples, screenshots or logs.
- A normal unwinding Rust panic in a draw method disables that widget. Memory errors, aborts, hangs and code running outside drawing callbacks are outside this protection.

### Fit a pill to its content

`WIDTH` is the initial width. In `pill()`, measure the full strings, include padding and gaps, and request a target independent of the current width. Topbar rounds up, limits the result to 32–512 logical pixels and animates the change. Call the same method on successive frames. An unchanged target schedules no work.

```rust
let title = ui.text_width(name, 14.0).min(132.0);
let number = ui.text_width(count, 14.0);
ui.set_pill_width(12.0 + title + 8.0 + number + 12.0);
ui.text([12.0, 0.0, title, 34.0], name, 14.0, ui.theme().dim);
ui.text([20.0 + title, 0.0, number, 34.0], count, 14.0, ui.theme().text);
```

For a thumbnail, call `ui.image_rgba([8., 7., 20., 20.], key, [w, h], &pixels, 5.)` and include its space in the layout. Use a stable `u64` key per image revision. The host caches four images per view. Supply tightly packed straight-alpha RGBA8 data up to 160×160 pixels. Decode and resize on a worker. The method returns false for invalid dimensions or buffer length. Provide a simple fallback, and use local sample pixels in demo mode.

## Game stats

[Game stats](../examples/plugins/game_stats/src/lib.rs) displays concurrent players, total visits and the last 24 samples. It requests public data from the [Roblox games API](https://create.roblox.com/docs/cloud/reference/domains/games) every two minutes by default while drawing, or on Refresh. The simulator uses fictional values. A network failure keeps the last reading and shows a status in the center panel.

```powershell
$bar = (Get-Process -Name topbar | Select-Object -First 1).Path
New-Item -ItemType Directory -Force -Path shots | Out-Null
cargo build --manifest-path examples/plugins/game_stats/Cargo.toml --release --target-dir target/plugins
if ($LASTEXITCODE) { throw 'Plugin build failed' }
& $bar sim 'plugin target/plugins/release/game_stats.dll; media off; wait 1; shot shots/stats.png 0 0 1920 96' | Out-String
```

Use **Settings → Mods → Install…** to select `target/plugins/release/game_stats.dll`. Open **Game stats**, enter the experience’s numeric **Universe ID**, choose a refresh interval of 30–3600 seconds and press **Apply**. A zero ID falls back to the existing `TOPBAR_ROBLOX_UNIVERSE_ID` environment variable. This example reads public counters. For private metrics use an authorized source in your own worker.

## Using Codex

Open the installed `mods` folder in Codex. Its `AGENTS.md` covers the complete workflow. Describe your widget and any data source or controls it needs. Include “preview only” to skip installation.
