import { createHash } from 'node:crypto'
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { basename, join } from 'node:path'
import { afterEach, beforeEach, expect, test } from 'vitest'
import { binary } from '../lib/native.js'
import { build } from '../scripts/action.mjs'

const pkg = JSON.parse(await readFile(new URL('../package.json', import.meta.url), 'utf8'))
const data = await readFile(binary)
const digest = 'sha256:' + createHash('sha256').update(data).digest('hex')
let dir, env

beforeEach(async () => {
  dir = await mkdtemp(join(tmpdir(), 'wspackager action '))
  env = {
    WSP_SOURCE: dir,
    WSP_DESTINATION: join(dir, 'build here/{name}.tar.gz'),
    WSP_PIP: 'first=custom.xml\nsecond=other.xml',
    GITHUB_OUTPUT: join(dir, 'outputs'),
    RUNNER_TEMP: dir,
  }
})

afterEach(async () => rm(dir, { recursive: true, force: true }))

const get =
  (hash = digest) =>
  async (url) => {
    const base = 'https://api.github.com/repos/SoftCreatRMedia/wspackager-rs/releases'
    if (url === base + '/assets/123') return new Response(data)
    expect(url).toBe(base + '/tags/v' + pkg.version)
    return Response.json({
      tag_name: 'v' + pkg.version,
      assets: [{ name: basename(binary), digest: hash, size: data.length, id: 123 }],
    })
  }

test('runs the verified host binary and exports the archive for later steps', async () => {
  await writeFile(
    join(dir, 'package.xml'),
    '<package name="test"><packageinformation><version>1.0.0</version></packageinformation><authorinformation><author>Test</author></authorinformation><instructions><instruction type="first"/><instruction type="second"/></instructions></package>'
  )
  await writeFile(join(dir, 'custom.xml'), '<data/>')
  await writeFile(join(dir, 'other.xml'), '<data/>')
  await build(env, get())
  const output = await readFile(env.GITHUB_OUTPUT, 'utf8')
  const archive = join(dir, 'build here/test.tar.gz')
  expect(output).toContain(`path=${archive}\nfilename=test.tar.gz\nfilesize=`)
  expect((await readFile(archive)).length).toBeGreaterThan(0)
})

test('never runs an unverified release binary', async () => {
  await expect(build(env, get('sha256:wrong'))).rejects.toThrow('Invalid SHA-256')
  await expect(readFile(env.GITHUB_OUTPUT)).rejects.toMatchObject({ code: 'ENOENT' })
})
