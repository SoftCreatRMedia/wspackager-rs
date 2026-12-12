#!/bin/bash
# Automator passes each selected Finder folder as a separate argument.
set -euo pipefail
for folder in "$@"; do
  if ! result=$(/usr/local/bin/wspackager --json --source="$folder" --destination="$folder"); then
    printf '%s\n' "$result" >&2
    exit 1
  fi
  archive=$(printf '%s' "$result" | /usr/bin/plutil -extract result.path raw -o - -)
  /usr/bin/open -R "$archive"
done
