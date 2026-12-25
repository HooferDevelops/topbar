# Building widgets for Topbar

This folder is a live Topbar installation. When the user asks you to make a widget, implement it, test it, inspect the rendered result, then install it here. Respect requests for advice, source only or preview only. Keep Topbar running. Work only on the requested widget and preserve the user's settings, other widgets and bundled references.

## Keep the design minimal

- Start with the one thing the user wants to see at a glance. Build one pill. Put useful details and actions in the expanding **center island**. Follow explicit requests and preserve existing functionality when simplifying a design.
- **Pill** — Show the primary value with one identifying cue, such as a short name or a monochrome icon. Omit redundant labels, decorative dots, badges and extra meters. Keep a small, consistent gap. Measure variable text with `ui.text_width(text, size)` and call `ui.set_pill_width(total)` from Rust `pill()`. Topbar animates the width. Cap long names and keep the value visible. For requested artwork use `ui.image_rgba` with a stable key and a small thumbnail decoded off the UI thread.
- **Center panel** — Draw directly on the island's background. Keep content clear of its rounded corners. Group content with alignment, spacing and type size. Avoid nested cards, inner pills, boxed charts, decorative dividers and footers. Use theme colors and reserve accents for meaningful changes or actions.
- **Text** — Keep units and context needed to read the data. Skip subtitles, instructions, duplicate values and routine status like “Live”, “Online” or “Every 1m”. Keep IDs and refresh intervals in settings. Flag stale, missing or failed data briefly where the value appears.
- **Controls** — Include only useful actions. Show navigation only when there are multiple items. Prefer a compact built-in icon with a comfortable hit area and keyboard access. Avoid a full row for a secondary action.

For example, a rotating game widget could show `Crystal Caverns  1.3M` in the pill. On open, show the game name, precise player count and a single unboxed trend line. Keep game switching discreet. Use the SDK examples for implementation details. Apply these design defaults even when an example contains extra UI.

## Pick the implementation

Topbar handles pill clicks, the center island animation, focus and dismissal. Use JSON `rows` for a custom center panel or `open` for a built-in panel. For Rust, set `const PANEL: [f32; 2]` and implement `fn panel(&mut self, ui: &Ui)`. Keep coordinates local to the panel. Never build a separate window or attach a popup below the pill.

- Use [JSON](docs/MODS.md) for built-in values, meters, shortcuts, lists and values from a local `.data.json` file. See [Vitals](docs/examples/mods/vitals.json) and [Build](docs/examples/mods/build.json).
- Use a [native Rust plugin](docs/plugin-sdk/README.md) for custom drawing, controls, API calls or other code. The [SDK source](docs/plugin-sdk/src/lib.rs) defines the drawing and settings APIs. [Game stats](docs/examples/plugins/game_stats/src/lib.rs) demonstrates fetching data and drawing a chart. DLLs run with the user's permissions even in preview. Review code before executing it and never load an untrusted binary.

## Prepare

Run PowerShell from the folder containing this file. No Topbar checkout is needed. Keep these variables across steps or repeat the setup in each shell. Replace `my_widget` with a stable ID beginning with a lowercase letter, using lowercase letters, digits and underscores, up to 48 characters. Check the root, `native/` and `docs/examples/plugins/` for collisions. For an existing widget keep its filename, settings keys and source.

```powershell
$ErrorActionPreference = 'Stop'
$root = (Get-Location).Path
$id = 'my_widget'
if (!(Test-Path -LiteralPath 'docs/MODS.md')) { throw 'Start in the Topbar mods folder' }
$bar = (Get-Process -Name topbar -ErrorAction SilentlyContinue | Where-Object { $_.Path } | Select-Object -First 1).Path
if (!$bar) { throw 'Set $bar to the installed topbar.exe path' }
New-Item -ItemType Directory -Force -Path .work | Out-Null
```

Use the executable for this profile if multiple installations exist. Keep drafts and screenshots in `.work/`. Only put finished widgets in the watched locations.

## Build one of the following

### JSON

Write UTF-8 `.work/<id>.json` with `"version": 1` using the documented fields. For updates, start with a copy of the installed file. Keep any preview `<id>.data.json` next to the draft. Never replace live data with fixtures.

```powershell
$file = ".work/$id.json"
& $bar --check-mod $file | Out-String
if ($LASTEXITCODE) { throw 'Widget validation failed' }
$source = "mod $file"
```

### Rust

For a new plugin, run `& .\docs\plugin-sdk\new.ps1 $id` once. Edit `docs/examples/plugins/<id>/src/lib.rs` and its Cargo manifest. Keep the local SDK dependency. Implement `Widget` and use `topbar_sdk::export!`. Expose non-secret options via `SETTINGS` in Settings → Mods. Keep credentials out of files, logs and screenshots.

Use deterministic samples in `ui.demo()` before any system, disk or network access. Keep initialization and drawing fast. Put I/O on a worker with timeouts, bounded responses and one request in flight. Notify the UI through `ui.waker()` when data changes. Stop workers on drop without blocking the UI. Test parsing, failures and stale values with fixtures.

```powershell
$manifest = "docs/examples/plugins/$id/Cargo.toml"
cargo fmt --manifest-path $manifest
if ($LASTEXITCODE) { throw 'Formatting failed' }
cargo test --manifest-path $manifest --release --target-dir .work/target
if ($LASTEXITCODE) { throw 'Plugin tests failed' }
cargo build --manifest-path $manifest --release --target-dir .work/target
if ($LASTEXITCODE) { throw 'Plugin build failed' }
$file = ".work/target/release/$id.dll"
$source = "plugin $file"
```

## Preview before installing

```powershell
& $bar sim "$source; media off; wait 1; shot .work/$id-pill.png 0 0 1920 96; rest 2" | Out-String
if ($LASTEXITCODE) { throw 'Preview failed' }
```

Open the PNG and check visibility, spacing, clipping and contrast. A settled static widget should report `rest: {}`. For interactive widgets, read the pill's center coordinates from the image. Repeat the simulation replacing `rest 2` with `click X Y; wait 0.6; shot .work/$id-open.png` using those numbers. Inspect that image too. Exercise actions with clicks and keys such as `key down; key enter`. Fix issues and rerun checks before installing.

Verify that clicking the pill expands the island at the top center of the screen and Escape restores the previous activity. Review at actual size with long names, large numbers and missing data. Remove anything that adds no information or action. Shrink the layout to fit, then render and inspect it again.

## Install and verify

For **new JSON widgets** copy only the validated draft. For updates, back up the requested file in `.work/` and replace only that file. Preserve its sidecar.

```powershell
$dest = Join-Path $root "$id.json"
[System.IO.File]::Copy((Join-Path $root $file), $dest, $false)
```

For **native plugins** use the installer. Change `--install-plugin` to `--update-plugin` only when updating that same widget.

```powershell
$dest = Join-Path $root "native/$id.dll"
$previousHome = $env:TOPBAR_HOME
try {
    $env:TOPBAR_HOME = Split-Path -Parent $root
    & $bar --install-plugin $file | Out-String
    if ($LASTEXITCODE) { throw 'Plugin installation failed' }
} finally {
    $env:TOPBAR_HOME = $previousHome
}
```

For either format, verify the installed bytes.

```powershell
if ((Get-FileHash -LiteralPath $file).Hash -ne (Get-FileHash -LiteralPath $dest).Hash) {
    throw 'Installed file differs from the tested build'
}
```

Topbar hot reloads the file. Preserve disabled and hidden states. If needed, use **Settings → Mods → Reload**. Report what was built, link the source, preview and installed file, summarize checks and mention any settings or live access still needed. Distinguish simulator results from live verification.
