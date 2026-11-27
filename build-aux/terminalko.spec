# Spec for building Terminalko locally with rpmbuild.
#
# Note on the network: %%build runs cargo, which fetches the crate index and the
# dependencies. That is fine here and not acceptable in a sandboxed build such as
# Fedora's koji, which builds offline. For an offline build, vendor first:
#
#     cargo vendor build-aux/vendor
#
# and add a .cargo/config.toml pointing at it, or package the crates the Fedora
# way with %%cargo_prep and rust-*-devel packages.

Name:           terminalko
Version:        0.1.0
Release:        1%{?dist}
Summary:        A terminal emulator organised around sessions

License:        BSD-2-Clause
URL:            https://github.com/dusansimic/terminalko
Source0:        %{name}-%{version}.tar.xz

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
# The window renders with VTE and talks to its own agent; both are shipped here,
# but the terminal library is a runtime dependency of the binary.
Requires:       vte291-gtk4%{?_isa}

%description
Terminalko is a terminal emulator built around sessions rather than tabs.
Sessions live in a vertical sidebar, can be grouped into folders, carry a colour
of their own, and can be configured once and started automatically.

A session marked persistent keeps running when its window closes, because a
separate agent owns the pseudo-terminal: reopening Terminalko reattaches to the
work already in progress. Sessions can be local, over ssh, inside a container
(podman, docker, toolbox or distrobox) or privileged.

%prep
%autosetup

%build
%meson
%meson_build

%install
%meson_install

%check
%meson_test

%files
%license LICENSE
%doc README.md NOTICE
%{_bindir}/terminalko
%{_bindir}/terminalko-agent
%{_bindir}/terminalkoctl
%{_datadir}/applications/me.dusansimic.terminalko.desktop
%{_datadir}/metainfo/me.dusansimic.terminalko.metainfo.xml
%{_datadir}/glib-2.0/schemas/me.dusansimic.terminalko.gschema.xml
%{_datadir}/glib-2.0/schemas/me.dusansimic.terminalko.folder.gschema.xml
%{_datadir}/glib-2.0/schemas/me.dusansimic.terminalko.session.gschema.xml
%{_datadir}/icons/hicolor/scalable/apps/me.dusansimic.terminalko.svg
%{_datadir}/icons/hicolor/symbolic/apps/me.dusansimic.terminalko-symbolic.svg

%changelog
* Wed Aug 19 2026 Dušan Simić <dusan.simic1810@gmail.com> - 0.1.0-1
- First packaged build
