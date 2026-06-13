project('typio-engine-mozc', 'c', 'cpp',
    version: '0.2.0',
    default_options: [
        'c_std=c23',
        'cpp_std=c++17',
        'warning_level=2',
        'werror=false',
    ],
    meson_version: '>=1.0.0',
)

add_project_arguments('-D_POSIX_C_SOURCE=200809L', language: ['c', 'cpp'])

# ── Dependencies ──────────────────────────────────────────────────────────
# Pre-1.0 libtypio ships the ABI version inside the package version, so the
# .pc reports the libtypio release (e.g. 0.1.x). Rebuild against each release.
typio_abi_dep = dependency('typio-engine-abi', version: '>= 0.1')
protobuf_dep = dependency('protobuf', required: true)
protoc = find_program('protoc', required: true)

worker_install_dir = get_option('libexecdir') / 'typio' / 'engines'
manifest_install_dir = get_option('datadir') / 'typio' / 'engines'

subdir('src')

engine_cpp_args = ['-DTYPIO_ENGINE_MOZC_VERSION="' + meson.project_version() + '"']

mozc_worker = executable('typio-engine-mozc',
    mozc_sources, proto_src, files('src/worker_main.c'),
    dependencies: [typio_abi_dep, protobuf_dep],
    include_directories: include_directories('src'),
    cpp_args: engine_cpp_args,
    install: true,
    install_dir: worker_install_dir,
)

dev_manifest_conf = configuration_data()
dev_manifest_conf.set('ENGINE_COMMAND', './typio-engine-mozc')
configure_file(
    input: 'typio-engine-mozc.toml.in',
    output: 'typio-engine-mozc.toml',
    configuration: dev_manifest_conf,
)

install_manifest_conf = configuration_data()
install_manifest_conf.set(
    'ENGINE_COMMAND',
    get_option('prefix') / worker_install_dir / 'typio-engine-mozc',
)
installed_manifest = configure_file(
    input: 'typio-engine-mozc.toml.in',
    output: 'typio-engine-mozc.installed.toml',
    configuration: install_manifest_conf,
)
install_data(installed_manifest,
    install_dir: manifest_install_dir,
    rename: 'typio-engine-mozc.toml',
)

# Install engine and mode icons through the standard freedesktop icon theme.
# The manifest and Typio ABI expose icon names, never repository-local paths.
install_subdir('data/icons/hicolor',
    install_dir: get_option('datadir') / 'icons',
)
install_data('data/icons/LICENSE.mozc',
    install_dir: get_option('datadir') / 'licenses' / meson.project_name(),
)
