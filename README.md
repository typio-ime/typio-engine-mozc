# typio-engine-mozc

The [Mozc](https://github.com/google/mozc) Japanese input engine for the
[Typio](https://github.com/typio-ime/typio) input method framework, packaged as a
standalone worker.

It builds to `typio-engine-mozc`, which a Typio host starts as an
out-of-process worker from the `typio-engine-mozc.toml` manifest. The engine
talks to a running `mozc_server` over its Unix-domain-socket IPC using protobuf
— no Mozc client library is required.

## Building

Requires the [Typio](https://github.com/typio-ime/typio) engine ABI
(provides `typio-engine-abi.pc`), `protobuf`, and `protoc`.

```sh
meson setup build
ninja -C build
ninja -C build install
```

The install step places the engine's symbolic icons in the standard
`<datadir>/icons/hicolor/scalable/apps` theme directory.

If libtypio is not installed system-wide, build `typio-core` in a local Typio
workspace and point pkg-config at its release output:

```sh
cargo build --release -p typio-core --manifest-path /path/to/typio/Cargo.toml
PKG_CONFIG_PATH=/path/to/typio/target/release meson setup build
```

For the full contributor workflow — running a development host against this
build directory and troubleshooting discovery errors — see
[Setup](docs/dev/setup.md).

## Runtime

Needs a running `mozc_server` (from the system Mozc package). The engine
auto-discovers the server socket; see `MOZC_SERVER_PATH` in
`src/mozc_engine.cc` for the launch fallback.

## ABI

Targets Typio Engine Protocol and links the libtypio engine ABI headers for
engine-facing types and helper functions. Pre-1.0: rebuild against each
libtypio release.
