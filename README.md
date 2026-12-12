# WoltLab Suite Packager

📦 Build WoltLab Suite plugins locally or in GitHub Actions with a fast,
zero-config Rust packager.

Run `wspackager` in a folder containing `package.xml` to build an installable
archive. The standalone executable runs without Node.js, npm, or a Rust toolchain.

This repository contains the 3.0 port of
[SoftCreatRMedia/wspackager](https://github.com/SoftCreatRMedia/wspackager).
The compatibility fixtures and JavaScript tests are based on version 2.2.0
(`d3119c4`). The project uses the [MIT license](LICENSE).

## GitHub Actions

The first stable 3.x release creates the `v3` tag. Use it to follow stable 3.x
updates, or pin an exact release such as `v3.0.0`. Set `artifact-name` to upload
the finished archive in the same step. Omit it to keep the archive in the workspace.

```yaml
name: Package
on: [push]
permissions:
  contents: read
jobs:
  package:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v7
      - uses: SoftCreatRMedia/wspackager-rs@v3
        id: package
        with:
          artifact-name: woltlab-package
```

The Action uses the runner's existing Node.js and Bash to fetch the native
executable for the exact release, verifies its size and SHA-256 digest, and
runs it. No package installation, Rust compilation, or JSON parsing step is
required in the calling workflow. It accepts `source`, `destination`, and
`pip` (one `name=file` per line). Later steps can read
`${{ steps.package.outputs.path }}`, `filename`, and `filesize`.

## Installers and updates

Download installers from [Releases](https://github.com/SoftCreatRMedia/wspackager-rs/releases)
or the `dist/` directory in the combined CI artifact. Windows and Linux builds
are available for `x64` and `arm64`.

- **Windows** — For interactive setup, we recommend `wspackager-win32-x64-setup.exe`
  or its ARM64 counterpart. The Rust wizard includes the MSI and works offline.
  The separate MSI uses the standard Windows Installer interface. Both install for your
  account and offer Explorer integration, user PATH, and optional automatic
  updates. Right-click a folder or the background of an open folder and choose
  **Build WoltLab package**. Windows 11 may list it under **Show more options**.
  Both menu entries run the same command. Click a green success notification
  to select the generated archive in File Explorer. If the destination folder
  is already open, wspackager brings that window forward and selects the file.
  Click a red failure notification to open that build's log in Notepad.
  Windows notification preferences for
  **WoltLab Suite Packager** apply. Remove the program via Installed apps.
  For a silent install use
  `msiexec /i wspackager-win32-x64.msi /qn ADDLOCAL=Core,Menus,Path,Updates`.
- **macOS** — The universal `wspackager-darwin-universal.pkg` installs
  `/usr/local/bin/wspackager` and a Finder Quick Action for Intel and Apple
  Silicon Macs. Select a plugin folder and choose **Quick Actions → Build
  WoltLab Package**. Finder reveals the resulting archive in that folder.
  The package installs for all users and requires administrator approval.
  It is currently unsigned and has not been notarized by Apple.
- **Linux AppImage** — Run `chmod +x wspackager-linux-x64.AppImage`, then
  execute the file in the package directory. If FUSE is unavailable, pass
  `--appimage-extract-and-run` before the packager options.
- **Debian and Ubuntu** — Run `sudo apt install ./wspackager-linux-x64.deb`.
  To opt into daily updates, enable the provided systemd timer with
  `sudo systemctl enable --now wspackager-update.timer`. Disable it with
  `sudo systemctl disable --now wspackager-update.timer`. To update once,
  use `sudo wspackager --update`. The update uses `dpkg`.

```sh
wspackager --check-update
wspackager --update
wspackager --auto-update on
wspackager --auto-update status
wspackager --auto-update off
```

Updates use the system curl client and the latest stable public GitHub Release
from this repository. A newer version, matching platform and package type,
byte count, and GitHub-provided SHA-256 digest are required. The digest is
delivered by GitHub over HTTPS. There is no separate publisher signature.
Windows Installer handles upgrades for both Windows setup options. The macOS
package opens the verified update in Installer for approval. Standalone
executables and AppImages update in place. Update npm installations with npm.

Automatic checks are off by default. When enabled for a standalone, AppImage,
or Windows installation, a successful interactive build starts a background
check at most once a day. CI, `--json`, `--quiet`, and the JavaScript API skip
background checks. Use `--check-update` to see connection or release errors.

## Explorer notifications and logs

Each successful Explorer build saves the archive path under
`%LOCALAPPDATA%\wspackager\notifications`. The notification carries a random
ID. If the archive has been moved or deleted, clicking the notification leaves
Explorer unchanged.

Each failed Explorer build writes a separate diagnostic file under
`%LOCALAPPDATA%\wspackager\logs`. It includes the UTC timestamp, packager
version, source folder, error code and full error details. Malformed XML
reports include the parser's line, column and explanation. If a log cannot
be written, the notification still shows the error.

Both kinds of notification link expire after 24 hours. The next Explorer
build or notification activation removes expired path records and logs.
Generated archives are never removed by this cleanup. The `wspackager-show:`
and `wspackager-log:` handlers accept only their own generated IDs.
Direct CLI calls and the JavaScript API do not create these records.

## Get started

Download a standalone executable and `SHA256SUMS` from the release. The
`wspackager` artifact from CI also contains the npm tarball and puts the
following executables under `native/`.

| Platform | x64                        | ARM64                        |
| -------- | -------------------------- | ---------------------------- |
| Windows  | `wspackager-win32-x64.exe` | `wspackager-win32-arm64.exe` |
| Linux    | `wspackager-linux-x64`     | `wspackager-linux-arm64`     |
| macOS    | `wspackager-darwin-x64`    | `wspackager-darwin-arm64`    |

Rename the executable to `wspackager` or `wspackager.exe` and place it on your
`PATH`. On Linux and macOS, run `chmod +x wspackager` after extracting the ZIP.
To build and install from a checkout with a current stable Rust toolchain, run
`cargo install --locked --path .`.

Run `wspackager` in the directory containing `package.xml`. The default output is
`{name}_v{version}.tar.gz` in the current directory. Spaces in the version become
underscores.

```sh
wspackager
wspackager -s ./plugin -d './build/{name}/{version}.tar.gz'
wspackager --pip custom=custom.xml --pip resources=resources.tar --json
```

| Option                           | Effect                                                                                                   |
| -------------------------------- | -------------------------------------------------------------------------------------------------------- |
| `-s, --source [path]`            | Read package sources from this directory. Defaults to the current directory.                             |
| `-d, --destination [path]`       | Write to a directory or a file ending in `.tar`, `.tar.gz` or `.tgz`. Supports `{name}` and `{version}`. |
| `--pip <name=file>`              | Set a default file for an instruction type. Repeat to set more defaults.                                 |
| `-q, --quiet`                    | Suppress normal output. Errors still go to stderr.                                                       |
| `--json`                         | Write a JSON result or error. Takes precedence over `--quiet`.                                           |
| `-h, --help` and `-V, --version` | Print help or version as text.                                                                           |

On success, `--json` writes `ok`, `tool`, `source`, `destination`, and `result`
to stdout. Use `.result.path` for the actual archive. On failure it writes
`ok: false` and `error` in the same context to stderr and exits with status 1.
The error includes `name`, `message`, and, where available, `code` and `meta`.

```sh
result=$(wspackager --json) || exit 1
archive=$(printf '%s' "$result" | jq -er 'select(.ok) | .result.path') || exit 1
test -f "$archive"
```

## Package layout

The packager reads install and update instructions, ignores groups with a
`<void />` element, and deduplicates paths. An explicit instruction path takes
priority over a default. Built-in defaults include `files.tar`, `templates.tar`,
`acptemplates.tar`, `language/*.xml`, and `install.sql`. XML-based instructions
fall back to `<type>.xml`.

- Existing archives are included directly. For a missing `files.tar`, the
  packager archives the contents of `files/`. A script may be provided by
  exactly one such directory when it is absent from the package root.
- A required or optional package with a `file` attribute may be a prebuilt
  archive or a source directory. When the matching directory is missing,
  the packager searches under the archive's parent for the package identifier.
- For `style.tgz`, an unpacked `style/` takes priority. Its `style.xml` can
  request template and image archives. The unpacked subdirectories stay out
  of the finished style. As in 2.2, a successful rebuild removes a stale
  style archive from the source directory. Failed publication restores it.
- Relative paths are case-sensitive. Parent traversal, absolute paths,
  symlinks, junctions, special files, and unmatched required globs are rejected.
  Source trees should remain unchanged while the build runs.
- XML files are limited to 16 MiB. Included packages may nest up to 64 levels.
  Archive paths are limited to 511 UTF-8 bytes for WoltLab's long-name reader.
  Generated archives use sorted entries, normalized modes and zero timestamps.
  Compare unpacked contents when migrating from 2.x.

## JavaScript and TypeScript

The npm tarball includes native binaries and an ESM wrapper with type declarations.
Install the CI artifact with `npm install ./softcreatr-wspackager-3.0.0.tgz`.
The wrapper requires Node.js 22.13 or newer. It selects the executable for the
current OS and architecture without an install script or a network download.

```js
import { run } from '@softcreatr/wspackager'

const { filename, path, filesize } = await run({
  cwd: process.cwd(),
  source: './plugin',
  destination: './build/{name}/{version}.tar.gz',
  pips: { custom: 'custom.xml' },
  quiet: true,
})
```

The default export also exposes `run`. Relative paths resolve against `cwd`.
Failures reject the promise with the native error details.

## Development

```sh
cargo build --release --locked
cargo test --locked
npm ci
npm run check
```

The native library exposes `wspackager::run(&Options)`. See `src/lib.rs` for a
minimal example. The Rust suite exercises the library and CLI directly. The npm
suite builds the host executable and tests the wrapper, archive contents, CLI
output, and failure recovery. Two former Node filesystem mocks are covered by
Rust transaction tests and end-to-end failures.

`npm run build` prepares a host-only build for local testing. CI builds each OS's
two architectures, checks the host executable again, and combines all six
executables in one npm tarball. The packaging job verifies the file list and
version, installs the tarball offline, and compares CLI and JavaScript API output.

## Preparing a release

Keep the versions in `Cargo.toml`, `package.json` and both lockfiles in sync.
Push a version tag on the matching commit to publish a GitHub Release.

```sh
git tag v3.0.0
git push origin v3.0.0
```

Branch pushes, pull requests and manual runs only build and test. A version
tag runs the same checks, then creates a draft with generated notes. The
release job verifies checksums, uploads the six binaries, installers and a
flat `SHA256SUMS`, and checks GitHub's digests before publishing.

If you create the tag by publishing a release in GitHub, CI adds the missing
files to that release and preserves your title and notes. For immutable
releases, push the tag first so CI can upload the files before publication.
To recover from an interrupted upload, rerun the failed release job with the
same CI artifact. It refuses to overwrite a different file.

A stable release advances its major tag (for example `v3`) unless a newer
stable version in that series already exists. Tags like `v3.1.0-beta.1` create
prereleases and leave the major tag and stable updater channel alone.
Publishing to the npm registry is a separate step.

Linux distribution builds require the two musl targets, squashfs-tools and
dpkg-deb. Run `node scripts/build.mjs --distribution` and then
`bash packaging/linux/build.sh`. Windows builds require the x64 and ARM64
MSVC tools and Rust targets. Run the same distribution command followed by
`./packaging/windows/build.ps1`. The script downloads the pinned WiX toolset
and verifies its SHA-256 checksum. Use `-WixBin` to supply a local toolset.
On macOS, follow the distribution build with `bash packaging/macos/build.sh`
to combine the two binaries and build the universal package with Apple's tools.
