# Topbar mods

Use **Settings → Mods** to install a widget, switch it on or off, or change its settings. Select **Docs** to find these guides again.

## Choose a starting point

- [Write a JSON widget](docs/MODS.md) for a pill, meter, shortcut or center island panel. Try [Tasks](docs/examples/mods/tasks.json), [Vitals](docs/examples/mods/vitals.json) or [Build](docs/examples/mods/build.json) with its [sample data](docs/examples/mods/build.data.json).
- [Build a native Rust plugin](docs/plugin-sdk/README.md) for custom drawing, buttons, API requests and background work. The [starter](docs/plugin-sdk/starter.rs) and [Game stats example](docs/examples/plugins/game_stats/src/lib.rs) use the included [SDK](docs/plugin-sdk/src/lib.rs).

The `docs` folder is a self-contained workspace. Open PowerShell there for the guide commands. Keep Topbar running for previews. Rust plugins also need a Rust toolchain for Windows.

## Where files go

| Location | Contents |
| --- | --- |
| This folder | Installed JSON widgets and their optional `.data.json` files |
| `native/` | Installed native DLLs. Only use code you trust. DLLs run with your Windows permissions |
| `docs/` | Guides, source, tools and examples. Topbar does not activate widgets here |

Make a copy with a unique filename before editing an example. Topbar reloads changes to installed files automatically. Keep the same filename to preserve a widget's position and settings. Select **Reload** to rescan manually.

## Using Codex

Open this **mods** folder in Codex. [AGENTS.md](AGENTS.md) tells Codex how to build, test, preview and install widgets. Try a request like this one.

> Make a memory pill that shows used RAM in GB and opens a panel with CPU usage and uptime.

Add “preview only” to try a design before installing it.
