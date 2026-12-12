#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/../.."
bin=/usr/local/bin/wspackager
workflow='/Library/Services/Build WoltLab Package.workflow'
if [[ -e "$bin" || -e "$workflow" ]]; then
  echo 'A packager installation already exists on this Mac.' >&2
  exit 1
fi
# Only run this system installation test on a disposable GitHub-hosted runner.
[[ ${RUNNER_ENVIRONMENT:-} = github-hosted ]]
sudo /usr/sbin/installer -pkg dist/wspackager-darwin-universal.pkg -target /
lipo -verify_arch x86_64 arm64 "$bin"
test "$("$bin" --version)" = "$(node -p "require('./package.json').version")"
cmp LICENSE /usr/local/share/doc/wspackager/LICENSE
plutil -lint "$workflow/Contents/Info.plist" "$workflow/Contents/document.wflow"
folder="$RUNNER_TEMP/Build & verify this folder"
cp -R test/simple-package "$folder"
"$bin" --source="$folder" --destination="$RUNNER_TEMP/cli.tar.gz" --json
/usr/bin/automator -i "$folder" "$workflow"
cmp "$RUNNER_TEMP/cli.tar.gz" "$folder/com.example.test_v1.0.0.tar.gz"
