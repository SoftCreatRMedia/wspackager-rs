import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { mkdtempSync, readFileSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { pathToFileURL } from 'node:url'

const temp = mkdtempSync(join(tmpdir(), 'wspackager installed '))
try {
  const cli = join(temp, 'node_modules/@softcreatr/wspackager/lib/bin.js')
  const source = resolve('test/simple-package')
  execFileSync(
    'npm',
    ['install', '--no-audit', '--no-fund', '--ignore-scripts', '--offline', resolve(process.argv[2])],
    {
      cwd: temp,
      stdio: 'inherit',
    }
  )
  const json = JSON.parse(
    execFileSync(process.execPath, [cli, '--json', '-s', source], { cwd: temp, encoding: 'utf8' })
  )
  assert.equal(json.ok, true)
  const { default: api, run } = await import(new URL('./index.js', pathToFileURL(cli)))
  assert.equal(api.run, run)
  const result = await run({ cwd: temp, source, destination: 'api.tgz', quiet: true })
  assert.deepEqual(readFileSync(result.path), readFileSync(json.result.path))
} finally {
  rmSync(temp, { recursive: true, force: true })
}
