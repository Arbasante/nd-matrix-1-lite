#!/usr/bin/env bash
# Makes dist/*.deb, dist/*.rpm and dist/*.tar.gz from a finished release build.
# Needs: dpkg-deb, rpmbuild. Usage: packaging/linux/build.sh [folder with the built files]
set -euo pipefail
cd "$(dirname "$0")/../.."
bin=$(realpath "${1:-target/release}")
here=$PWD/packaging/linux
name=nd-matrix-1-lite
title="ND Matrix 1 Lite"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
# RPM release number: raise it (RELEASE=2 packaging/linux/build.sh) to rebuild the same version
# as an update of an installed package.
release=${RELEASE:-1}
summary="Pianos, organ, synth and effects for playing live, alone or in a DAW"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p dist

# tree <root> <library folder>: the installed files.
tree() {
  local root=$1 lib=$2
  local vst3="$root/$lib/vst3/$title.vst3/Contents/x86_64-linux"
  install -Dm755 "$bin/$name" "$root/usr/bin/$name"
  install -Dm755 "$bin/libnd_matrix_1_lite_plugin.so" "$vst3/$title.so"
  install -Dm755 "$bin/libnd_matrix_1_lite_plugin.so" "$root/$lib/clap/$title.clap"
  install -Dm644 "$here/$name.desktop" "$root/usr/share/applications/$name.desktop"
  install -Dm644 "$here/$name.svg" "$root/usr/share/icons/hicolor/scalable/apps/$name.svg"
  install -Dm644 "$here/95-$name.conf" "$root/etc/security/limits.d/95-$name.conf"
  docs "$root/usr/share/doc/$name"
  strip --strip-unneeded "$root/usr/bin/$name" "$vst3/$title.so" "$root/$lib/clap/$title.clap"
}

docs() {
  install -d "$1"
  install -m644 README.md LICENSE ADDITIONAL-PERMISSIONS.md TRADEMARKS.md "$1/"
  install -m644 "herramientas/ND Lite - Samplear VST.lua" "$1/"
  if [ -f THIRD_PARTY_LICENSES.html ]; then
    install -m644 THIRD_PARTY_LICENSES.html "$1/"
  fi
}

# --- Debian, Ubuntu, Mint
deb=$work/deb
tree "$deb" usr/lib
install -Dm644 LICENSE "$deb/usr/share/doc/$name/copyright"
install -d "$deb/DEBIAN"
echo "/etc/security/limits.d/95-$name.conf" > "$deb/DEBIAN/conffiles"
# X11, GL and the keyboard library are opened at run time, so they are not in the files' own lists.
cat > "$deb/DEBIAN/control" <<CONTROL
Package: $name
Version: $version
Section: sound
Priority: optional
Architecture: amd64
Maintainer: ND Matrix Contributors <noreply@users.noreply.github.com>
Installed-Size: $(du -sk "$deb/usr" | cut -f1)
Depends: libc6 (>= 2.36), libgcc-s1, libasound2 | libasound2t64, libgl1, libegl1, libx11-6, libx11-xcb1, libxcb1, libxcursor1, libxi6, libxrandr2, libxkbcommon0, libxkbcommon-x11-0
Recommends: pipewire-jack | libjack-jackd2-0, xdg-desktop-portal
Description: $summary
 Eight piano channels in eight banks, the organ, a synth and effects. The program
 runs by itself; the package also installs it as a VST3 and CLAP instrument.
CONTROL
dpkg-deb --root-owner-group --build "$deb" "dist/${name}_${version}_amd64.deb"

# --- Fedora
rpm=$work/rpm
tree "$rpm" usr/lib64
cat > "$work/$name.spec" <<SPEC
Name: $name
Version: $version
Release: $release
Summary: $summary
License: PolyForm-Noncommercial-1.0.0
BuildArch: x86_64
Requires: libglvnd-glx, libglvnd-egl, libX11, libX11-xcb, libxcb, libXcursor, libXi, libXrandr, libxkbcommon, libxkbcommon-x11
Recommends: pipewire-jack-audio-connection-kit, xdg-desktop-portal
# The plugins are for hosts, not libraries for other packages.
%global __provides_exclude_from ^/usr/lib64/(vst3|clap)/.*$
%global debug_package %{nil}
%global __os_install_post %{nil}
%global _build_id_links none

%description
Eight piano channels in eight banks, the organ, a synth and effects. The program
runs by itself; the package also installs it as a VST3 and CLAP instrument.

%install
mkdir -p "%{buildroot}"
cp -a "$rpm/." "%{buildroot}/"

%files
%defattr(-,root,root,-)
/usr/bin/$name
"/usr/lib64/vst3/$title.vst3"
"/usr/lib64/clap/$title.clap"
/usr/share/applications/$name.desktop
/usr/share/icons/hicolor/scalable/apps/$name.svg
/usr/share/doc/$name
%config(noreplace) /etc/security/limits.d/95-$name.conf
SPEC
rpmbuild -bb --target x86_64 --define "_topdir $work/rpmbuild" --define "_rpmdir $work/out" "$work/$name.spec"
cp "$work"/out/x86_64/*.rpm "dist/$name-$version-$release.x86_64.rpm"

# --- Any other distribution: program and plugins to copy by hand
tar=$work/$name-$version-linux-x86_64
install -Dm755 "$deb/usr/bin/$name" "$tar/$name"
cp -a "$deb/usr/lib/vst3/$title.vst3" "$deb/usr/lib/clap/$title.clap" "$tar/"
docs "$tar"
tar -C "$work" --owner=0 --group=0 -czf "dist/$(basename "$tar").tar.gz" "$(basename "$tar")"
ls -l dist
