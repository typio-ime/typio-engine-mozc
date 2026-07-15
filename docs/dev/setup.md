# Setup

How to build `typio-engine-mozc` and load it into a development Typio host.

## Prerequisites

| Need | Why |
|------|-----|
| Meson `>= 1.0` and Ninja | Build system |
| C++17 compiler | The engine is C++ |
| `protobuf` + `protoc` | Generates and links the Mozc IPC message types |
| libtypio engine ABI (`typio-engine-abi.pc`) | Engine-facing headers and helper symbols |
| A running `mozc_server` (runtime only) | The engine is a thin IPC client; it converts nothing on its own |

The engine does **not** need the Mozc client library — only a reachable
`mozc_server` socket at runtime.

## Configure

```bash
meson setup build
```

## Build

```bash
ninja -C build
```

This produces `build/typio-engine-mozc` and `build/typio-engine-mozc.toml`.
The manifest `name = "mozc"` is the engine identifier exposed to config and
the CLI.

An installed build also places the engine and mode SVGs under
`<datadir>/icons/hicolor/scalable/apps`. The manifest and runtime mode
metadata expose freedesktop icon names that resolve through this theme.

## Development Run

A development host loads the engine straight from this repository's build
directory — there is no install step in the dev loop. `--engine-dir` is
repeatable and takes highest precedence. Point the host at `build/`, which
contains both the worker and its development manifest:

```bash
LD_LIBRARY_PATH=/path/to/typio/target/release \
  /path/to/typio/target/release/typio --verbose \
  --engine-dir "$PWD/build"
```

To load this engine alongside others, repeat `--engine-dir` or set the
colon-separated `$TYPIO_ENGINE_PATH` (PATH-style):

```bash
export TYPIO_ENGINE_PATH="/path/to/typio-engine-mozc/build:/path/to/typio-engine-rime/build"
```

The host auto-scans only its compile-time system manifest directory;
`--engine-dir` and `$TYPIO_ENGINE_PATH` are explicit opt-ins, and no per-user
directory is scanned by default (see
[Typio ADR-0025](https://github.com/typio-ime/typio/blob/main/docs/adr/0025-engine-discovery-search-path.md)).

## Local Dependencies

When libtypio is not installed system-wide, build `typio-core` from the Typio
workspace and point pkg-config at its release output before configuring:

```bash
cargo build --release -p typio-core --manifest-path /path/to/typio/Cargo.toml
PKG_CONFIG_PATH=/path/to/typio/target/release meson setup build
```

Pre-1.0, libtypio ships its engine ABI version inside the package version, so
`typio-engine-abi.pc` reports the libtypio release (e.g. `0.1.x`) and the
engine-facing headers and helper functions can change. Rebuild this engine
against **each** libtypio release until Typio Engine Protocol is stabilized.

## Troubleshooting

| Symptom | First check |
|---------|-------------|
| `meson setup` fails: `typio-engine-abi … not found` | Set `PKG_CONFIG_PATH` to the libtypio build output (see [Local Dependencies](#local-dependencies)). |
| `meson setup` fails on the version constraint | The `.pc` reports the libtypio package version; build against a release `>= 0.1`. |
| Host starts but never lists `mozc` | `typio-engine-mozc.toml` must live in a scanned directory and its `command` must point at an executable worker. |
| Host logs worker startup failures | Rebuild against the host's libtypio release and confirm the worker is executable. |
| Engine loads but no conversion happens | Ensure `mozc_server` is installed and running; see `MOZC_SERVER_PATH` in `src/mozc_engine.cc` for the launch fallback. |
| Tray shows a generic or missing icon | Install the project so its SVGs reach `<datadir>/icons/hicolor/scalable/apps`, then refresh the desktop icon cache if the distribution requires it. |

## See Also

- [README](../../README.md) — what the engine is and the shortest build path.
- [Typio engine-author guide](https://github.com/typio-ime/typio/blob/main/crates/typio-core/docs/engine-author.md)
  — the engine ABI and authoring contract.
- [Typio engine discovery reference](https://github.com/typio-ime/typio/blob/main/docs/reference/engine-discovery.md)
  — the host's discovery precedence, filename rules, and per-engine icon
  directory.
