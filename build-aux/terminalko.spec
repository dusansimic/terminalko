# Spec for building Terminalko with rpmbuild.
#
# It builds offline: the crates come from a second source tarball rather than
# from crates.io, so the build is reproducible and works in a sandboxed chroot
# such as koji's or COPR's. Both tarballs have to be in place first:
#
#     meson setup build
#     meson dist -C build --no-tests            # terminalko-VERSION.tar.xz
#     cp build/meson-dist/terminalko-*.tar.xz ~/rpmbuild/SOURCES/
#     build-aux/make-vendor-tarball.sh          # terminalko-VERSION-vendor.tar.xz
#     rpmbuild -ba build-aux/terminalko.spec
#
# Packaging the crates the Fedora way instead — %%cargo_prep with rust-*-devel
# packages — is what an official Fedora review would ask for; it would replace
# meson in %%build and is deliberately not done here.

Name:           terminalko
Version:        0.2.0
Release:        1%{?dist}
Summary:        A terminal emulator organised around workspaces

License:        BSD-2-Clause
URL:            https://github.com/dusansimic/terminalko
# Produced by `meson dist`, which archives the tag rather than the worktree, and
# attached to the release by the packaging job in .github/workflows/ci.yml.
Source0:        %{url}/releases/download/v%{version}/%{name}-%{version}.tar.xz
# Every crate the workspace depends on, from build-aux/make-vendor-tarball.sh.
Source1:        %{url}/releases/download/v%{version}/%{name}-%{version}-vendor.tar.xz

BuildRequires:  meson >= 1.5.0
BuildRequires:  ninja-build
BuildRequires:  gcc
BuildRequires:  cargo >= 1.85
BuildRequires:  rust >= 1.85
BuildRequires:  blueprint-compiler
BuildRequires:  pkgconfig(glib-2.0) >= 2.84
BuildRequires:  pkgconfig(gio-2.0) >= 2.84
BuildRequires:  pkgconfig(gtk4) >= 4.20
BuildRequires:  pkgconfig(libadwaita-1) >= 1.9
BuildRequires:  pkgconfig(vte-2.91-gtk4) >= 0.78
BuildRequires:  desktop-file-utils
BuildRequires:  libappstream-glib

Requires:       hicolor-icon-theme
# The GTK, libadwaita and VTE libraries are picked up as soname dependencies from
# the binaries themselves, so they are deliberately not listed here.

%description
Terminalko is a terminal emulator organised around workspaces. A
workspace is a named, coloured working directory; its terminals open as
tabs inside it, and the sidebar switches between workspaces the way
tabs switch between terminals. Each workspace's tab overview shows its
terminals at a glance, and every new terminal starts in the workspace's
directory.

%prep
%autosetup -a 1

# cargo reads this from the directory holding the manifest, and it is what makes
# --offline resolvable: every dependency is already in vendor/.
mkdir -p .cargo
cat > .cargo/config.toml <<'EOF'
[source.crates-io]
replace-with = "vendored-sources"

[source.vendored-sources]
directory = "vendor"
EOF

%build
# Read by build-aux/cargo-build.sh and cargo-test.sh, which pass --offline. The
# build must fail rather than reach the network: a fetch here would mean the
# vendor tarball does not match Cargo.lock.
export TK_OFFLINE=1
%meson
%meson_build

%install
%meson_install

%check
# Runs the data suite (desktop entry, metainfo) and the workspace's own tests.
export TK_OFFLINE=1
%meson_test

%files
%license LICENSE
%doc README.md NOTICE
%{_bindir}/terminalko
%{_mandir}/man1/terminalko.1*
%{_datadir}/applications/me.dusansimic.terminalko.desktop
%{_datadir}/metainfo/me.dusansimic.terminalko.metainfo.xml
%{_datadir}/glib-2.0/schemas/me.dusansimic.terminalko.gschema.xml
%{_datadir}/glib-2.0/schemas/me.dusansimic.terminalko.workspace.gschema.xml
%{_datadir}/icons/hicolor/scalable/apps/me.dusansimic.terminalko.svg
%{_datadir}/icons/hicolor/symbolic/apps/me.dusansimic.terminalko-symbolic.svg

%changelog
* Fri Nov 27 2026 Dušan Simić <dusan.simic1810@gmail.com> - 0.2.0-1
- Organise around persisted workspaces with runtime-only local tabs
- Remove sessions, folders, the session agent and terminalkoctl; ship one
  binary and two schemas
- Breaking: saved sessions and folders are not migrated

* Thu Aug 20 2026 Dušan Simić <dusan.simic1810@gmail.com> - 0.1.0-2
- Build offline from a vendored crate tarball
- Run the workspace tests in %%check
- Ship man pages

* Wed Aug 19 2026 Dušan Simić <dusan.simic1810@gmail.com> - 0.1.0-1
- First packaged build
