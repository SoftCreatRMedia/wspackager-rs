const arches = ['x64', 'arm64']
export const binaries = ['linux', 'darwin', 'win32'].flatMap((os) =>
  arches.map((arch) => `wspackager-${os}-${arch}${os === 'win32' ? '.exe' : ''}`)
)
export const installers = [
  'wspackager-darwin-universal.pkg',
  ...arches.flatMap((arch) => [
    `wspackager-win32-${arch}.msi`,
    `wspackager-win32-${arch}-setup.exe`,
    `wspackager-linux-${arch}.deb`,
    `wspackager-linux-${arch}.AppImage`,
  ]),
]
