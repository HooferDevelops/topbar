# Topbar

A top bar for Windows that replaces the taskbar. Rust, Win32/WinRT through `windows` 0.62, Direct2D on a DirectComposition swapchain. No web view, no UI framework.

## Layout

| Path | What |
|---|---|
| `src/ui/` | Immediate-mode UI: `Ui`, `Rect`, `Color`, `Spring`, widgets, text field, `menu` (context menus) |
| `src/gfx/` | Canvas (`Gfx`, reachable through `Ui`), text style `T`, `Layer` effects, `Image`, SVG paths, icon glyphs, SDF shape pass with glass (`shape.hlsl`), blurred copies of the screen for it (`backdrop.rs`) |
| `src/state.rs` | `State`: everything the UI shows. UI thread only |
| `src/services/*.rs` | One data source per file: its model, `demo()` sample data, `start()` thread, `CMD` channel |
| `src/bar/*.rs` | Pills (`trait Pill`), laid out by `bar/mod.rs` |
| `src/island/*.rs` | Centre island: `trait Compact` (live activities) and `trait View` (panels), morphing in `island/mod.rs` |
| `src/platform/` | Windows, message loop, app bar, auto-hide (`reveal.rs`), screen capture for glass (`capture.rs`), taskbar, hotkeys, drag and drop, clipboard, shell |
| `src/sim.rs` | Headless simulator; read its header for the script language |

Read `ui/mod.rs`, `ui/widgets.rs`, `gfx/mod.rs` (method signatures), `island/mod.rs`, `state.rs` before writing UI. `bar/ram.rs`, `bar/status.rs`, `island/media.rs` (`MediaCompact`) and `ui/menu.rs` are the style reference.

## Rules of the code

- Services run on their own thread (`services::spawn`), block freely, and publish with `bus::post(move |s| s.x = ...)`. Post only when something changed. UI code never blocks: send a command through the service's `CMD` instead.
- Background work must be near zero when idle. Prefer events over polling; poll slowly otherwise.
- UI code reads time from `s.now` / `ui.time`, never from the system. Ask for future frames with `ui.repaint_after(secs)`; springs repaint by themselves.
- When `s.demo` is true nothing may touch the system or the disk. `CMD.send` is already a no-op then.
- `demo()` data must keep the UI looking full. Extend it when you extend the model.
- Never panic on bad system data. No `unwrap` on OS results. Release handles, GDI objects, COM references, hooks.
- Persist user data with `config::save_json` / `load_json`. Settings go in `config.rs`.
- Comments only where the code cannot speak for itself.

## Look

- Dark, dense, calm. Every colour from `ui.theme`, or an icon's own colour. 8 px rhythm, panel padding `island::PAD`, cards radius 12, inner rows radius 10.
- As few words as possible. No descriptions, hints, subtitles or explanations under titles; no "click to..." text. Icon, value, short label. Empty state: one short word or an icon.
- Everything that changes moves: springs for size and position, `rolling_text` for numbers, `toggle_t` fades. Nothing pops.
- Hover and press feedback on everything clickable. Keyboard works where a list or field is present.
- Icons are Segoe Fluent glyphs (`gfx/icons.rs`; check that a new codepoint renders) or small SVG paths. The font has no emoji-style colour icons except through Segoe UI Emoji text.

## Testing

    cargo build
    target/debug/topbar.exe sim "open launcher; wait 0.5; type 18% of 240; wait 0.4; shot shots/x.png"

Look at the PNG. Crop with `shot f.png X Y W H`. `film` writes frame sequences for animation. `live` uses real services in place of samples. `bg f.png` is what glass bends; try a photo, a white page and a grid. A debug build with `TOPBAR_HOME` set runs next to the real bar. Unit-test parsers and pure logic with `cargo test`.
