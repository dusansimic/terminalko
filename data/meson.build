conf = configuration_data()
conf.set('APP_ID', app_id)
conf.set('VERSION', meson.project_version())

desktop_file = configure_file(
  input: 'me.dusansimic.terminalko.desktop.in',
  output: app_id + '.desktop',
  configuration: conf,
  install: true,
  install_dir: datadir / 'applications',
)

desktop_file_validate = find_program('desktop-file-validate', required: false)
if desktop_file_validate.found()
  test(
    'validate-desktop-file',
    desktop_file_validate,
    args: [desktop_file],
    suite: 'data',
  )
endif

metainfo_file = configure_file(
  input: 'me.dusansimic.terminalko.metainfo.xml.in',
  output: app_id + '.metainfo.xml',
  configuration: conf,
  install: true,
  install_dir: datadir / 'metainfo',
)

appstreamcli = find_program('appstreamcli', required: false)
if appstreamcli.found()
  test(
    'validate-metainfo',
    appstreamcli,
    args: ['validate', '--no-net', '--explain', metainfo_file],
    suite: 'data',
  )
endif

# The schema IDs do not vary with the profile: a development build shares
# preferences with the installed application on purpose.
#
# Both matter. The workspace schema is relocatable, instantiated per UUID, and
# GLib treats a missing schema as fatal — an installed build without it aborts
# as soon as it touches a workspace.
install_data(
  [
    'me.dusansimic.terminalko.gschema.xml',
    'me.dusansimic.terminalko.workspace.gschema.xml',
  ],
  install_dir: datadir / 'glib-2.0' / 'schemas',
)

install_data(
  'icons/me.dusansimic.terminalko.svg',
  install_dir: datadir / 'icons' / 'hicolor' / 'scalable' / 'apps',
  rename: app_id + '.svg',
)

install_data(
  'icons/me.dusansimic.terminalko-symbolic.svg',
  install_dir: datadir / 'icons' / 'hicolor' / 'symbolic' / 'apps',
  rename: app_id + '-symbolic.svg',
)

# The name is not profile dependent: a development build is run from the
# checkout, and the page describes the command rather than the build.
configure_file(
  input: 'man/terminalko.1',
  output: 'terminalko.1',
  configuration: conf,
  install: true,
  install_dir: get_option('mandir') / 'man1',
)
