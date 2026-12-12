#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
version=$(node -p "require('./package.json').version")
# Debian sorts a tilde before the final version. A dash would start a revision.
deb_version=${version//-/\~}
mkdir -p dist
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT

for arch in x64 arm64; do
  case "$arch" in
    x64) cpu=x86_64; deb=amd64; hash=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d ;;
    arm64) cpu=aarch64; deb=arm64; hash=00cbdfcf917cc6c0ff6d3347d59e0ca1f7f45a6df1a428a0d6d8a78664d87444 ;;
  esac
  name=wspackager-linux-$arch
  pkg="$work/$arch"
  install -Dm755 "native/$name" "$pkg/usr/bin/wspackager"
  install -Dm644 assets/wspackager-256.png "$pkg/usr/share/icons/hicolor/256x256/apps/wspackager.png"
  install -Dm644 LICENSE "$pkg/usr/share/doc/wspackager/copyright"
  install -Dm644 README.md "$pkg/usr/share/doc/wspackager/README.md"
  for unit in service timer; do
    install -Dm644 "packaging/linux/wspackager-update.$unit" "$pkg/lib/systemd/system/wspackager-update.$unit"
  done
  mkdir -p "$pkg/DEBIAN"
  cat > "$pkg/DEBIAN/control" <<CONTROL
Package: wspackager
Version: $deb_version
Architecture: $deb
Section: devel
Priority: optional
Maintainer: Sascha Greuel <sascha@softcreatr.de>
Homepage: https://github.com/SoftCreatRMedia/wspackager-rs
Recommends: curl, ca-certificates
Description: WoltLab Suite Packager
 Builds WoltLab Suite archives directly from package.xml instructions.
CONTROL
  dpkg-deb --root-owner-group --build "$pkg" "dist/$name.deb"
  dpkg-deb --extract "dist/$name.deb" "$work/unpacked-$arch"
  cmp "native/$name" "$work/unpacked-$arch/usr/bin/wspackager"

  app="$work/$arch.AppDir"
  install -Dm755 "native/$name" "$app/usr/bin/wspackager"
  install -Dm644 LICENSE "$app/usr/share/doc/wspackager/LICENSE"
  ln -s usr/bin/wspackager "$app/AppRun"
  cp packaging/linux/wspackager.desktop "$app/"
  cp assets/wspackager-256.png "$app/wspackager.png"
  ln -s wspackager.png "$app/.DirIcon"
  runtime="$work/runtime-$cpu"
  curl --proto '=https' --proto-redir '=https' -fsSL --retry 3 \
    "https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-$cpu" -o "$runtime"
  echo "$hash  $runtime" | sha256sum --check
  mksquashfs "$app" "$work/$arch.squashfs" -noappend -all-root -no-xattrs -no-progress -quiet -comp gzip
  cat "$runtime" "$work/$arch.squashfs" > "dist/$name.AppImage"
  chmod +x "dist/$name.AppImage"
  unsquashfs -o "$(stat -c %s "$runtime")" -cat "dist/$name.AppImage" usr/bin/wspackager | cmp - "native/$name"
done

test "$(dist/wspackager-linux-x64.AppImage --appimage-extract-and-run --version)" = "$version"
test "$("$work/unpacked-x64/usr/bin/wspackager" --version)" = "$version"
