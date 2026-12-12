import { createHash } from 'node:crypto'
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { basename, join } from 'node:path'
import { afterEach, beforeEach, expect, test } from 'vitest'
import { binaries, installers } from '../scripts/assets.mjs'
import { publish } from '../scripts/release.mjs'

const sha = 'a'.repeat(40)
const hash = (data) => createHash('sha256').update(data).digest('hex')
let dir, calls, release, history, refs

beforeEach(() => {
  dir = mkdtempSync(join(tmpdir(), 'wspackager release '))
  let sums = ''
  for (const [folder, files] of [
    ['native', binaries],
    ['dist', installers],
  ]) {
    mkdirSync(join(dir, folder))
    for (const name of files) {
      writeFileSync(join(dir, folder, name), name)
      sums += `${hash(name)}  ${folder}/${name}\n`
    }
  }
  writeFileSync(join(dir, 'SHA256SUMS'), sums)
  calls = []
  history = []
  refs = []
  release = undefined
})

afterEach(() => rmSync(dir, { recursive: true, force: true }))

// Simulate the GitHub CLI, including an API response for each page of releases.
function gh(command, action, ...args) {
  action = action.replace('repos/{owner}/{repo}/', '')
  calls.push([action, ...args])
  if (command === 'api') {
    if (action.startsWith('commits/refs/tags/')) return JSON.stringify({ sha })
    if (action.startsWith('releases?')) return JSON.stringify([[], history])
    if (action.startsWith('git/matching-refs/')) return JSON.stringify(refs)
    if (action.startsWith('git/refs')) return '{}'
  }
  if (action === 'create') {
    release = {
      tagName: args[0],
      isDraft: true,
      isPrerelease: args.includes('--prerelease=true'),
      assets: [],
    }
  } else if (action === 'upload') {
    for (const path of args.slice(1)) {
      release.assets.push({ name: basename(path), digest: 'sha256:' + hash(readFileSync(path)) })
    }
  } else if (action === 'edit') {
    release.isDraft = false
  } else if (action !== 'view') throw new Error('Unexpected request ' + action)
  return JSON.stringify(release)
}

function run(version = '3.2.0', overrides = {}) {
  publish({ tag: 'v' + version, version, dir, sha, ...overrides }, gh)
}

test('publishes the tested assets with flat checksums and generated notes before creating v3', () => {
  run()
  expect(calls.find(([cmd]) => cmd === 'create')).toEqual(
    expect.arrayContaining(['--draft', '--generate-notes', '--verify-tag'])
  )
  expect(calls.at(-3)).toEqual(expect.arrayContaining(['edit', '--draft=false', '--latest=true']))
  expect(calls.at(-1)).toEqual(['git/refs', '-f', 'ref=refs/tags/v3', '-f', 'sha=' + sha])
  expect(release.assets.map((a) => a.name)).toEqual([...binaries, ...installers, 'SHA256SUMS'])
  const sums = readFileSync(join(dir, 'release', 'SHA256SUMS'), 'utf8')
  for (const name of [...binaries, ...installers]) expect(sums).toContain(`${hash(name)}  ${name}\n`)
})

test('publishes prereleases without moving a stable tag or latest', () => {
  run('3.0.0-beta.1')
  expect(release.isPrerelease).toBe(true)
  expect(calls.at(-1)).toEqual(expect.arrayContaining(['edit', '--latest=false']))
})

test('does not roll back v3 or latest when an older build finishes late', () => {
  history.push({ tag_name: 'v3.10.0' })
  run()
  expect(calls.at(-1)).toEqual(expect.arrayContaining(['edit', '--latest=false']))
})

test('updates only the affected major on a maintenance release and can retry publication', () => {
  history.push({ tag_name: 'v4.0.0' }, { tag_name: 'v3.9.0', draft: true })
  refs.push({ ref: 'refs/tags/v3', object: { sha: 'older' } })
  run()
  expect(calls.at(-3)).toContain('--latest=false')
  expect(calls.at(-1)).toEqual([
    'git/refs/tags/v3',
    '--method',
    'PATCH',
    '-F',
    'force=true',
    '-f',
    'sha=' + sha,
  ])
  history.push({ tag_name: release.tagName })
  calls = []
  run()
  expect(calls.filter(([cmd]) => ['create', 'upload', 'edit'].includes(cmd))).toEqual([])
  expect(calls.at(-1)[0]).toBe('git/refs/tags/v3')
})

test('fills a release published from GitHub before CI finished without changing its notes', () => {
  history.push({ tag_name: 'v3.2.0', draft: false })
  release = { tagName: 'v3.2.0', isDraft: false, isPrerelease: false, isImmutable: false, assets: [] }
  run()
  expect(release.assets.map((a) => a.name)).toEqual([...binaries, ...installers, 'SHA256SUMS'])
  expect(calls.filter(([cmd]) => ['create', 'edit'].includes(cmd))).toEqual([])
  expect(calls.at(-1)).toContain('ref=refs/tags/v3')
})

test('explains why an incomplete immutable release cannot be repaired', () => {
  history.push({ tag_name: 'v3.2.0', draft: false })
  release = { tagName: 'v3.2.0', isDraft: false, isPrerelease: false, isImmutable: true, assets: [] }
  expect(() => run()).toThrow('immutable release v3.2.0')
  expect(calls.at(-1)[0]).toBe('view')
})

test.each([true, false])('only uploads missing files and rejects changed assets (draft=%s)', (draft) => {
  history.push({ tag_name: 'v3.2.0', draft })
  release = {
    tagName: 'v3.2.0',
    isDraft: draft,
    isPrerelease: false,
    assets: [{ name: binaries[0], digest: 'bad' }],
  }
  expect(() => run()).toThrow('digest')
  expect(calls.at(-1)[0]).toBe('view')
  release.assets[0].digest = 'sha256:' + hash(binaries[0])
  run()
  expect(calls.find((c) => c[0] === 'upload')).not.toContain(join(dir, 'native', binaries[0]))
  expect(calls.some(([cmd]) => cmd === 'edit')).toBe(draft)
  expect(release.isDraft).toBe(false)
})

test('refuses mismatched tags, moved tags and damaged downloads before any upload', () => {
  for (const tag of ['v3', 'v3.2.1', 'v3.2.0-rc.1'])
    expect(() => run('3.2.0', { tag })).toThrow('version tag')
  expect(() => run('3.2.0', { sha: 'wrong' })).toThrow('moved')
  writeFileSync(join(dir, 'dist', installers[0]), 'changed')
  expect(() => run()).toThrow('Invalid CI artifact')
  expect(calls).toHaveLength(1)
})
