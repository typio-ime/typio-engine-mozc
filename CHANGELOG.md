# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- **Mozc server-path schema.** The worker now publishes
  `engines.mozc.server_path` during discovery, so strict config validation and
  settings clients can use the existing server override before activation.

### Changed

- **ABI compatibility gate.** The worker validates the engine's exported ABI
  version before reading schema metadata or constructing the C++ engine.

- **Schema-first worker handshake.** The shared worker now publishes engine
  config metadata in EngineHello before constructing the engine, supports
  host discovery probes that close before HostHello, and rejects a factory
  missing its required keyboard operation.

## [0.2.2] - 2026-06-23

### Fixed

- **Engine info language aligned with manifest.** `mozc_engine_info.language`
  now reports `ja` to match the manifest's `language = "ja"` (was `ja_JP`, a
  POSIX locale code rather than an IETF tag). Hosts read metadata from the
  manifest, so this is cosmetic when queried via the C ABI, but keeps the two
  sources of truth in agreement.

## [0.2.1] - 2026-06-19

### Changed

- Ship freedesktop symbolic icons for every Mozc composition mode, install
  them into the hicolor theme, and use their canonical `-symbolic` names in
  the manifest and runtime engine metadata.
- Report the active keyboard mode after every mode-affecting request: the
  worker now appends an `ACTIVE_MODE` line to `process-key`, `set-active-mode`,
  `reset`, and `focus-in` replies, so the host's indicator and tray track
  Mozc's composition mode (Hiragana/Katakana/ASCII/…) over the IPC boundary.
- `MODE` / `ACTIVE_MODE` lines now carry a trailing `salience` field
  (`0` quiet, `1` notable) after `is_active`, preserving the engine's on-focus
  auto-reveal intent.

### Fixed

- `mozc_base_ops` now provides `deactivate`, `on_config_change` and
  `availability`, matching the `TypioEngineBaseOps` contract in
  `libtypio include/typio/abi/engine.h` (all callbacks must be present;
  supply a no-op when the behaviour is not needed).
- `worker_main.c` is byte-identical to the shared harness used by the
  other engine workers: computed protocol hello engine_type, safer
  teardown ordering (deactivate → instance → engine).

## [0.2.0] - 2026-06-06

### Changed

- Build Mozc as a direct engine executable with a TOML manifest.
- Install the private worker under `<libexecdir>/typio/engines` and the
  manifest under `<datadir>/typio/engines`.
- Generate a relative-command manifest for development and an absolute-command
  manifest for installed packages.
