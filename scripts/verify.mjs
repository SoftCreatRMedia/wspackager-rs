import { execFileSync } from 'node:child_process'
import { chmodSync, readFileSync, readdirSync } from 'node:fs'
import assert from 'node:assert/strict'
import { binary } from '../lib/native.js'
import { binaries, installers } from './assets.mjs'

const pkg = JSON.parse(readFileSync('package.json', 'utf8'))
if (process.argv.includes('--all')) {
  assert.deepEqual(readdirSync('native').sort(), binaries.toSorted())
  for (const name of binaries) chmodSync('native/' + name, 0o755)
  assert.deepEqual(readdirSync('dist').sort(), installers.toSorted())
}
assert.equal(execFileSync(binary, ['--version'], { encoding: 'utf8' }).trim(), pkg.version)
