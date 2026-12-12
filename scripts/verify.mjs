import { execFileSync } from 'node:child_process'
import { chmodSync, readFileSync, readdirSync } from 'node:fs'
import assert from 'node:assert/strict'
import { binary } from '../lib/native.js'

const pkg = JSON.parse(readFileSync('package.json', 'utf8'))
if (process.argv.includes('--all')) {
  const expected = ['linux', 'darwin', 'win32'].flatMap((os) =>
    ['x64', 'arm64'].map((arch) => `wspackager-${os}-${arch}${os === 'win32' ? '.exe' : ''}`)
  )
  assert.deepEqual(readdirSync('native').sort(), expected.sort())
  for (const name of expected) chmodSync('native/' + name, 0o755)
  const installers = ['x64', 'arm64'].flatMap((arch) => [
    `wspackager-win32-${arch}.msi`,
    `wspackager-linux-${arch}.deb`,
    `wspackager-linux-${arch}.AppImage`,
  ])
  assert.deepEqual(readdirSync('dist').sort(), installers.sort())
}
assert.equal(execFileSync(binary, ['--version'], { encoding: 'utf8' }).trim(), pkg.version)
