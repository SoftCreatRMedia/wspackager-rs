import { execFile as execFileCallback } from 'node:child_process'
import { mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises'
import os from 'node:os'
import path from 'node:path'
import { promisify } from 'node:util'
import { afterEach, beforeEach, describe, expect, test } from 'vitest'
import { binary } from '../lib/native.js'

const execFile = promisify(execFileCallback)

describe('native tree rendering', () => {
  let cwd
  beforeEach(async () => {
    cwd = await mkdtemp(path.join(os.tmpdir(), 'wspackager tree '))
  })
  afterEach(async () => {
    await rm(cwd, { recursive: true, force: true })
  })

  const render = async (items) => {
    for (const file of items) {
      await mkdir(path.dirname(path.join(cwd, file)), { recursive: true })
      await writeFile(path.join(cwd, file), 'test')
    }
    const instructions = items.map((name) => `<instruction type="script">${name}</instruction>`).join('')
    await writeFile(
      path.join(cwd, 'package.xml'),
      `<package name="test"><packageinformation><version>1.0.0</version></packageinformation><authorinformation><author>Test</author></authorinformation><instructions type="install">${instructions}</instructions></package>`
    )
    const { stdout, stderr } = await execFile(binary, [], { cwd })
    expect(stderr).toBe('')
    return stdout.split('test_v1.0.0.tar.gz\n')[1].split('-> Package generated')[0]
  }

  test('does not lose continuation bars between nested sibling branches', async () => {
    expect(await render(['a/only/leaf.txt', 'b/first/leaf.txt', 'b/last.txt', 'z/end/leaf.txt'])).toBe(
      [
        '├── a',
        '│   └── only',
        '│       └── leaf.txt',
        '├── b',
        '│   ├── first',
        '│   │   └── leaf.txt',
        '│   └── last.txt',
        '├── package.xml',
        '└── z',
        '    └── end',
        '        └── leaf.txt',
        '',
      ].join('\n')
    )
  })

  test.each(['__proto__', 'constructor', 'toString', '_'])('handles %s at every depth', async (name) => {
    const output = await render([`${name}/${name}/leaf.txt`, `${name}/other.txt`])
    expect(output.split(name)).toHaveLength(3)
    expect(output).toContain('└── leaf.txt')
    expect(output).toContain('── other.txt')
  })

  test('sorts literal files with inherited names', async () => {
    expect(await render(['toString', '__proto__', 'constructor'])).toBe(
      '├── __proto__\n├── constructor\n├── package.xml\n└── toString\n'
    )
  })
})
