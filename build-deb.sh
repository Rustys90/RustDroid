#!/bin/sh
# Build rustdroid .deb — reproducible-ish: fixed timestamps, root ownership.
# v0.5.0: CLI + GUI binary + desktop launcher + icon + AppStream metainfo.
set -eu
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:$PATH"
export SOURCE_DATE_EPOCH="${SOURCE_DATE_EPOCH:-1767225600}"  # 2026-01-01 UTC

NAME=rustdroid
VERSION=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)
ARCH=amd64
DIST="$(cd .. && pwd)/dist"
DEB="$DIST/${NAME}_${VERSION}_${ARCH}.deb"

if [ "${SKIP_BUILD:-0}" != "1" ]; then
    cargo build --release --locked
fi
BIN=target/release/$NAME
GUI=target/release/${NAME}-gui
[ -x "$BIN" ] || { echo "missing $BIN" >&2; exit 1; }
[ -x "$GUI" ] || { echo "missing $GUI" >&2; exit 1; }

STAGE=$(mktemp -d)
trap 'rm -rf "$STAGE"' EXIT
mkdir -p "$STAGE/usr/share/icons/hicolor/scalable/apps" "$STAGE/usr/share/metainfo"
cat > "$STAGE/usr/share/icons/hicolor/scalable/apps/rustdroid.svg" <<'SVG'
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#2f9bff"/><stop offset=".6" stop-color="#7c4dff"/><stop offset="1" stop-color="#ff5fa2"/></linearGradient></defs><rect width="64" height="64" rx="14" fill="url(#g)"/><rect x="30" y="8" width="3" height="9" fill="#fff"/><circle cx="32" cy="8" r="4" fill="#ffd60a"/><rect x="14" y="18" width="36" height="28" rx="8" fill="#fff"/><circle cx="25" cy="30" r="3.5" fill="#1d1d1f"/><circle cx="39" cy="30" r="3.5" fill="#1d1d1f"/><path d="M28 36 L38 41 L28 46 Z" fill="#0a64d8"/></svg>
SVG
cat > "$STAGE/usr/share/metainfo/rustdroid.metainfo.xml" <<'XML'
<?xml version="1.0" encoding="UTF-8"?>
<component type="desktop-application">
  <id>io.github.rustys90.RustDroid</id>
  <name>RustDroid</name>
  <summary>Very light Android gaming shell for low-end Linux PCs</summary>
  <metadata_license>MIT</metadata_license>
  <project_license>MIT</project_license>
  <description><p>Light engines only (droiduin default, apklayer fallback): macOS-lookalike window/Dock UI, loading bars, custom APK install, keymap, potato tuning, 180p-8K hardware-locked resolution ladder. Zero crates. No full Android/Play Store.</p></description>
  <launchable type="desktop-id">rustdroid.desktop</launchable>
</component>
XML
mkdir -p "$STAGE/DEBIAN" \
         "$STAGE/usr/bin" \
         "$STAGE/usr/share/doc/$NAME" \
         "$STAGE/usr/share/applications" \
         "$STAGE/usr/share/$NAME/examples"

install -m 0755 "$BIN" "$STAGE/usr/bin/$NAME"
install -m 0755 "$GUI" "$STAGE/usr/bin/${NAME}-gui"
install -m 0644 packaging/rustdroid.desktop "$STAGE/usr/share/applications/rustdroid.desktop"
install -m 0644 README.md "$STAGE/usr/share/doc/$NAME/README.md"
install -m 0644 LICENSE "$STAGE/usr/share/doc/$NAME/copyright"
install -m 0644 NOTICE "$STAGE/usr/share/doc/$NAME/NOTICE"
install -m 0644 tools/fonts/FONT-LICENSES.txt "$STAGE/usr/share/doc/$NAME/FONT-LICENSES.txt"
gzip -9cn CHANGELOG.md > "$STAGE/usr/share/doc/$NAME/changelog.gz"
install -m 0644 examples/low-end.conf "$STAGE/usr/share/$NAME/examples/low-end.conf"
install -m 0644 keymaps/fps-default.keymap "$STAGE/usr/share/$NAME/examples/fps-default.keymap"

cat > "$STAGE/DEBIAN/control" <<EOF
Package: $NAME
Version: $VERSION
Section: games
Priority: optional
Architecture: $ARCH
Maintainer: Rusty <rustdroid@localhost>
Depends: libc6
Recommends: adb, zenity, grim | scrot, curl
Description: RustDroid — light Rust shell for Android gaming on Linux, low-end optimised
 RustDroid (package rustdroid) runs Android games through light
 translation engines only: droiduin default (lightest measured),
 apklayer compat fallback, Sober/Cordial external for Roblox.
 No full Android, no Play Store/Google sign-in (microG + Aurora
 Store + F-Droid download route). Host doctor, RAM budget 2 GB cap,
 engine recommend, custom game file install (.apk/.apks/.xapk/.apkm),
 zero-crate GUI, live keymap. Engines are user-triggered pinned
 downloads, never bundled. Requires Wayland + GPU for gameplay;
 run 'rustdroid doctor' to check a machine.
EOF

# Normalise permissions + timestamps for reproducibility.
find "$STAGE" -type d -exec chmod 0755 {} +
find "$STAGE/usr/share" -type f -exec chmod 0644 {} +
find "$STAGE" -exec touch -d "@$SOURCE_DATE_EPOCH" {} +

mkdir -p "$DIST"
dpkg-deb --root-owner-group --build "$STAGE" "$DEB" >/dev/null
echo "built: $DEB"
ls -l "$DEB"
sha256sum "$DEB"
