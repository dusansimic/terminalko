project(
  'terminalko',
  version: '0.1.0',
  meson_version: '>= 1.5.0',
  license: 'BSD-2-Clause',
  license_files: ['LICENSE'],
)

gnome = import('gnome')

profile = get_option('profile')
app_id = profile == 'development' ? 'me.dusansimic.terminalko.Devel' : 'me.dusansimic.terminalko'

prefix = get_option('prefix')
bindir = prefix / get_option('bindir')
datadir = prefix / get_option('datadir')
pkgdatadir = datadir / meson.project_name()

# The Rust bindings link against these. Checking here fails early with a
# readable message instead of deep inside a cargo build.
dependency('glib-2.0', version: '>= 2.84')
dependency('gio-2.0', version: '>= 2.84')
dependency('gtk4', version: '>= 4.20')
dependency('libadwaita-1', version: '>= 1.9')
dependency('vte-2.91-gtk4', version: '>= 0.78')

find_program('cargo')
find_program('blueprint-compiler')
find_program('glib-compile-resources')
find_program('glib-compile-schemas')

cargo_build = find_program('build-aux/cargo-build.sh')

cargo_env = environment()
cargo_env.set('CARGO_TARGET_DIR', meson.project_build_root() / 'cargo-target')
cargo_env.set('TK_MANIFEST_PATH', meson.project_source_root() / 'Cargo.toml')
cargo_env.set('TK_APP_ID', app_id)
cargo_env.set('TK_VERSION', meson.project_version())
cargo_env.set('TK_PKGDATADIR', pkgdatadir)

# The window, the session agent it starts, and the command line. They are
# installed side by side because the window looks for the agent next to itself.
binaries = ['terminalko', 'terminalko-agent', 'terminalkoctl']

cargo_build_target = custom_target(
  'cargo-build',
  output: binaries,
  command: [cargo_build, '@OUTDIR@', profile, binaries],
  env: cargo_env,
  build_by_default: true,
  build_always_stale: true,
  console: true,
  install: true,
  install_dir: bindir,
)

subdir('data')

# The data suite validates the desktop entry and the metainfo; this runs the
# workspace's own tests, so `meson test` — and an rpm's %check with it — covers
# the code and not only the files beside it. It reuses the profile and the target
# directory of the build above, so nothing is compiled twice, which is also why
# it must not run beside another cargo invocation.
cargo_test = find_program('build-aux/cargo-test.sh')

test(
  'cargo-test',
  cargo_test,
  args: [profile],
  env: cargo_env,
  suite: 'rust',
  timeout: 900,
  is_parallel: false,
  depends: cargo_build_target,
)

gnome.post_install(
  glib_compile_schemas: true,
  gtk_update_icon_cache: true,
  update_desktop_database: true,
)

summary(
  {
    'Profile': profile,
    'Application ID': app_id,
    'Prefix': prefix,
  },
  section: 'Configuration',
)
