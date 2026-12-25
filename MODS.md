# Writing a Topbar widget

For custom drawing, buttons, API calls or other code, use the [native Rust plugin SDK](plugin-sdk/README.md). The [Game stats example](examples/plugins/game_stats/src/lib.rs) includes a background HTTP request, history chart, manual refresh and deterministic preview data.

## JSON widgets

A widget is one UTF-8 JSON file. Topbar supplies the native pill, fonts, icons, animations and keyboard handling. Clicking a pill with rows expands the center island. Click the pill again or press Escape to collapse it. Topbar watches the folder for changes. You can build a widget without Rust or a Topbar restart.

## First widget

Open **Settings → Mods** and press **+** next to **Tasks** or **Vitals**. To install your own widget, select **Install…** and choose its JSON file. You can also use **Folder** and save the following as `tasks.json` there.

```json
{
  "version": 1,
  "name": "Tasks",
  "side": "left",
  "icon": "check",
  "text": "{todos} left",
  "open": "todo"
}
```

Click the pill to open your list. In **Mods**, click its row to set the position, pill text and icon. **Apply** saves overrides in `config.toml` and leaves the source file intact. **Reset fields** followed by **Apply** returns to the file's defaults. The switch disables the widget without losing its configuration. **Reload** refreshes all widgets. Editing files in the installed folder also refreshes them automatically.

Use Tab to focus the list, Up and Down to select a row, Space to toggle it and Enter to configure it. Escape returns from the editor without applying the draft. Move or hide it in **Edit bar**. Use **+** there to restore a hidden widget. Removing the file unloads it. The filename identifies the widget, so keep it stable when changing the display name.

The default folder is `%USERPROFILE%\.topbar\mods`. If you set `TOPBAR_HOME`, use its `mods` subfolder. Stick to lowercase letters, digits, hyphens and underscores, with a basename of 1 to 48 characters. The layout key in `config.toml` for the example is `mod.tasks`.

## Commands for agents

Open **Settings → Mods → Docs** and start PowerShell in the folder containing this file. The examples work there without a repository checkout. Keep Topbar running, or set `$bar` to the full path of your executable. In a source checkout, run the same commands from the repository root. Piping the output makes PowerShell wait for the GUI executable.

```powershell
$bar = (Get-Process -Name topbar | Select-Object -First 1).Path
New-Item -ItemType Directory -Force -Path shots | Out-Null
& $bar --check-mod .\examples\mods\vitals.json | Out-String
if ($LASTEXITCODE) { throw 'Fix the validation error before continuing' }
& $bar sim 'mod examples/mods/vitals.json; media off; wait 1; shot shots/widget-preview.png 0 0 1920 96; rest 2' | Out-String
```

Use the rendered pill's centre as the coordinates for `click X Y; wait 0.6; shot shots/details.png` in a second simulation. Try `key down; key enter` for row actions. A settled static widget should report `rest: {}` with media off. The simulator uses sample system values and explicitly supplied files. It does not install the widget.

To start directly in the installed folder, run `& $bar --new-mod my-widget | Out-String`. This creates a copy of the Vitals example and prints the path. It fails if the file already exists. Edit its name and content, then save. If you break a running widget, Topbar keeps its last working version. Use `--check-mod` for the validation error, or check `topbar.log` in the data folder.

## Version 1

| Field | Meaning |
| --- | --- |
| `version` | Required integer `1` |
| `name` | Required name in the editor and center panel, up to 26 characters |
| `text` | Required single-line template for the pill, up to 128 characters |
| `side` | Initial placement, `left`, `right` (default), or `hidden`. Existing layout and hide choices take precedence |
| `icon` | Optional white Fluent glyph from the list below |
| `meter` | Optional progress bar. Use a field name without braces |
| `open` | Name of a built-in panel to toggle when clicked |
| `rows` | Up to eight rows in the center island. Omit the top-level `open` when using rows. Escape from a row's destination returns to the widget |

Each row needs a `label` of up to 32 characters. Its optional fields are `value` (a template), `meter` and `open`. Use Up, Down and Enter to choose an action or Escape to dismiss. Keep labels short. Long content is truncated to fit. Unknown properties and unsupported fields fail validation. Each file is limited to 32 KiB. Up to 16 widgets can be active. Native widgets load first, then JSON widgets in filename order.

| Available fields | Output |
| --- | --- |
| `{cpu}`, `{ram}`, `{battery}`, `{volume}` | Numbers from 0 to 100. Add a literal `%` for display. These fields also support meters |
| `{ram_gb}`, `{uptime}`, `{apps}` | Used memory in GB, system uptime and number of open applications |
| `{time}`, `{date}`, `{weekday}` | Local clock, month and day, abbreviated weekday |
| `{temp}`, `{city}` | Temperature in the user's preferred unit and location |
| `{track}`, `{artist}`, `{todos}` | Current media and unfinished task count |
| `{data.key}` | A value from a companion data file. Missing values display as a dash |

Available icons include `cpu`, `ram`, `clock`, `calendar`, `check`, `bell`, `cloud`, `focus`, `globe`, `music`, `volume`, `wifi`, `display`, `terminal`, `power`, `apps` and `settings`.

Panel names are case insensitive. Use `dashboard`, `launcher`, `calendar`, `todo`, `notifications`, `stash`, `layouts`, `timer`, `focus`, `quick`, `settings`, `wallpaper`, `system`, `weather`, `github`, `ai`, `media`, `clocks` or `tray`.

## Bring your own data

Copy [build.json](examples/mods/build.json) and [build.data.json](examples/mods/build.data.json) into the mods folder together. A separate program or agent can update `build.data.json` whenever its state changes. For example, send a build progress update from PowerShell.

```powershell
$homeDir = if ($env:TOPBAR_HOME) { $env:TOPBAR_HOME } else { Join-Path $HOME '.topbar' }
$mods = Join-Path $homeDir 'mods'
$next = Join-Path $mods 'build.data.tmp'
@{ stage = 'Testing'; project = 'Topbar'; progress = 78; passed = 42 } |
    ConvertTo-Json | Set-Content -LiteralPath $next -Encoding utf8
Move-Item -LiteralPath $next -Destination (Join-Path $mods 'build.data.json') -Force
```

Use a flat object with simple lowercase keys using the filename character rules. Values can be numbers, booleans or single-line strings up to 128 characters. A meter like `"meter": "data.progress"` expects a number from 0 to 100. Topbar coalesces saves for about 150 ms. Publish only when values change. JSON files never execute code or start a data provider.

See [Vitals](examples/mods/vitals.json) for system meters and row actions and [Tasks](examples/mods/tasks.json) for a single-click shortcut.
