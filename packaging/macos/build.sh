#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/../.."
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
version=$(node -p "require('./package.json').version")
root="$work/root"
workflow="$root/Library/Services/Build WoltLab Package.workflow/Contents"
bin="$root/usr/local/bin/wspackager"
resources="$work/resources"
mkdir -p "$workflow" "$(dirname "$bin")" "$root/usr/local/share/doc/wspackager" "$resources" dist

lipo -create native/wspackager-darwin-{x64,arm64} -output "$bin"
chmod 755 "$bin"
lipo -verify_arch x86_64 arm64 "$bin"
codesign --force --sign - "$bin"
codesign --verify --all-architectures "$bin"
cp LICENSE "$root/usr/local/share/doc/wspackager/"
cp packaging/macos/{Info.plist,document.wflow} "$workflow/"
plutil -replace actions.0.action.ActionParameters.COMMAND_STRING -string "$(cat packaging/macos/finder.sh)" "$workflow/document.wflow"
plutil -lint "$workflow/Info.plist" "$workflow/document.wflow"

pkgbuild --root "$root" --install-location / --ownership recommended \
  --identifier dev.softcreatr.wspackager --version "$version" "$work/packager.pkg"
cp LICENSE "$resources/License.txt"
sips -z 328 164 assets/setup.png --out "$resources/panel.png" >/dev/null
productbuild --distribution packaging/macos/distribution.xml --resources "$resources" \
  --package-path "$work" dist/wspackager-darwin-universal.pkg
