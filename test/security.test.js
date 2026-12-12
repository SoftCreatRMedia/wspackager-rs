import fs from 'node:fs/promises'
import os from 'node:os'
import path from 'node:path'
import process from 'node:process'
import { afterEach, beforeEach, describe, expect, test } from 'vitest'
import * as tar from 'tar'
import { run } from '../lib/index.js'

const manifest = (instructions = '', dependencies = '', name = 'com.example.secure', version = '1.0.0') =>
  `<package name="${name}"><packageinformation><version>${version}</version></packageinformation><authorinformation><author>Test</author></authorinformation><instructions type="install">${instructions}</instructions>${dependencies}</package>`

describe('packaging security and failure recovery', () => {
  let root
  let source
  let destination

  beforeEach(async () => {
    root = await fs.mkdtemp(path.join(os.tmpdir(), 'wspackager-security-'))
    source = path.join(root, 'source')
    destination = path.join(root, 'package.tar.gz')
    await fs.mkdir(source)
  })

  afterEach(async () => {
    await fs.rm(root, { recursive: true, force: true })
  })

  // Unprivileged Windows accounts can create junctions even when file symlinks are disabled.
  const linkOutside = async (target, link) => {
    try {
      await fs.symlink(target, link)
    } catch (error) {
      if (process.platform !== 'win32' || error.code !== 'EPERM') throw error
      const dir = path.join(root, 'outside-directory')
      await fs.mkdir(dir)
      await fs.copyFile(target, path.join(dir, 'secret'))
      await fs.symlink(dir, link, 'junction')
    }
  }

  const writeManifest = async (xml) => fs.writeFile(path.join(source, 'package.xml'), xml)
  const build = (overrides = {}) => run({ source, destination, quiet: true, ...overrides })
  const addStyle = async () => {
    await fs.mkdir(path.join(source, 'style'))
    await fs.writeFile(
      path.join(source, 'style', 'style.xml'),
      '<style><files><images>images.tar</images></files></style>'
    )
    await fs.mkdir(path.join(source, 'style', 'images'))
    await fs.writeFile(path.join(source, 'style', 'images', 'preview.png'), 'image')
    await fs.writeFile(path.join(source, 'style.tgz'), 'original-style')
  }

  test.each([
    '../outside.tar',
    '/tmp/outside.tar',
    'C:\\outside.tar',
    'files/../../outside.tar',
    'files:stream.tar',
  ])('rejects unsafe instruction path %s before modifying files', async (file) => {
    await writeManifest(manifest(`<instruction type="file">${file}</instruction>`))
    await fs.writeFile(destination, 'previous-package')
    await expect(build()).rejects.toMatchObject({ code: 'SOURCE_PATH_INVALID' })
    expect(await fs.readFile(destination, 'utf8')).toBe('previous-package')
  })

  test.each([
    ['../escaped', '1.0.0'],
    ['com.example.secure', '../escaped'],
  ])('rejects filename traversal through package metadata %s %s', async (name, version) => {
    await writeManifest(manifest('', '', name, version))
    await expect(build()).rejects.toMatchObject({ code: 'PACKAGE_XML_STRUCTURE_INVALID' })
  })

  test('accepts required dependencies without file attributes', async () => {
    await writeManifest(
      manifest('', '<requiredpackages><requiredpackage>com.woltlab.wcf</requiredpackage></requiredpackages>')
    )
    await expect(build()).resolves.toMatchObject({ path: destination })
  })

  test('matches archive globs without including unrelated files or rebuilding existing archives', async () => {
    await writeManifest(manifest('<instruction type="file">archives/*.tar</instruction>'))
    await fs.mkdir(path.join(source, 'archives'))
    await fs.writeFile(path.join(source, 'archives', 'files.tar'), 'prebuilt')
    await fs.writeFile(path.join(source, 'archives', 'secret.txt'), 'excluded')
    await build()
    const entries = []
    await tar.t({ file: destination, onReadEntry: (entry) => entries.push(entry.path) })
    expect(entries.sort()).toEqual(['archives/', 'archives/files.tar', 'package.xml'])
    expect(await fs.readFile(path.join(source, 'archives', 'files.tar'), 'utf8')).toBe('prebuilt')
  })

  test('supports safe brace globs and rejects traversal hidden in brace expansion', async () => {
    await writeManifest(manifest('<instruction type="script">{one,two}.php</instruction>'))
    await fs.writeFile(path.join(source, 'one.php'), '<?php')
    await fs.writeFile(path.join(source, 'two.php'), '<?php')
    await expect(build()).resolves.toMatchObject({ path: destination })
    await writeManifest(manifest('<instruction type="script">{.,.}{.,.}/outside.php</instruction>'))
    await expect(build()).rejects.toMatchObject({ code: 'SOURCE_PATH_INVALID' })
  })

  test('rejects required file references that point to directories', async () => {
    await writeManifest(manifest('<instruction type="script">install.php</instruction>'))
    await fs.mkdir(path.join(source, 'install.php'))
    await expect(build()).rejects.toMatchObject({ code: 'REQUIRED_FILE_INVALID' })
  })

  test('limits XML manifest size before parsing', async () => {
    await writeManifest(manifest())
    await fs.truncate(path.join(source, 'package.xml'), 16 * 1024 * 1024 + 1)
    await expect(build()).rejects.toMatchObject({ code: 'PACKAGE_XML_TOO_LARGE' })
  })

  test('enforces exact source filename casing', async () => {
    await writeManifest(manifest('<instruction type="script">install.php</instruction>'))
    await fs.writeFile(path.join(source, 'Install.php'), '<?php')
    await expect(build()).rejects.toMatchObject({ code: 'REQUIRED_FILES_MISSING' })
  })

  test('rejects unmatched globs instead of silently omitting required files', async () => {
    await writeManifest(manifest('<instruction type="language"/>'))
    await expect(build()).rejects.toMatchObject({ code: 'REQUIRED_FILES_MISSING' })
  })

  test('rejects a symlinked source instruction', async () => {
    await writeManifest(manifest('<instruction type="script">install.php</instruction>'))
    const outside = path.join(root, 'outside.php')
    await fs.writeFile(outside, 'outside-content')
    await linkOutside(outside, path.join(source, 'install.php'))
    await expect(build()).rejects.toMatchObject({ code: 'SOURCE_SYMLINK' })
    expect(await fs.readFile(outside, 'utf8')).toBe('outside-content')
  })

  test('rejects nested symlinks without truncating a previous package or leaving prepacks', async () => {
    await writeManifest(manifest('<instruction type="file"/>'))
    await fs.mkdir(path.join(source, 'files'))
    const outside = path.join(root, 'secret')
    await fs.writeFile(outside, 'secret')
    await linkOutside(outside, path.join(source, 'files', 'leak'))
    await fs.writeFile(destination, 'previous-package')
    await expect(build()).rejects.toMatchObject({ code: 'SOURCE_FILE_TYPE_INVALID' })
    expect(await fs.readFile(destination, 'utf8')).toBe('previous-package')
    expect(await fs.readdir(source)).toEqual(['files', 'package.xml'])
  })

  test('keeps an existing style archive when an earlier prepack fails', async () => {
    await addStyle()
    await writeManifest(
      manifest('<instruction type="template"/><instruction type="style">style.tgz</instruction>')
    )
    await expect(build()).rejects.toMatchObject({ code: 'PREPACK_SOURCE_MISSING' })
    expect(await fs.readFile(path.join(source, 'style.tgz'), 'utf8')).toBe('original-style')
    await expect(fs.stat(path.join(source, 'style', 'images.tar'))).rejects.toMatchObject({ code: 'ENOENT' })
  })

  test('rebuilds style payload archives without including their unpacked source directories', async () => {
    await addStyle()
    await writeManifest(manifest('<instruction type="style">style.tgz</instruction>'))
    await build()
    const extracted = path.join(root, 'extracted')
    await fs.mkdir(extracted)
    await tar.x({ file: destination, cwd: extracted })
    const entries = []
    await tar.t({ file: path.join(extracted, 'style.tgz'), onReadEntry: (entry) => entries.push(entry.path) })
    expect(entries.sort()).toEqual(['images.tar', 'style.xml'])
    await expect(fs.stat(path.join(source, 'style.tgz'))).rejects.toMatchObject({ code: 'ENOENT' })
  })

  test('restores an existing style after a later output failure', async () => {
    await addStyle()
    await writeManifest(manifest('<instruction type="style">style.tgz</instruction>'))
    await fs.mkdir(destination)
    await expect(build()).rejects.toThrow()
    expect(await fs.readFile(path.join(source, 'style.tgz'), 'utf8')).toBe('original-style')
    await expect(fs.stat(path.join(source, 'style', 'images.tar'))).rejects.toMatchObject({ code: 'ENOENT' })
    expect((await fs.readdir(root)).some((entry) => entry.startsWith('.wspackager-'))).toBe(false)
  })

  test('keeps stale styles and the destination intact on a late sibling failure', async () => {
    await addStyle()
    await writeManifest(
      manifest('<instruction type="style">style.tgz</instruction><instruction type="template"/>')
    )
    await fs.writeFile(destination, 'previous')
    await expect(build()).rejects.toMatchObject({ code: 'PREPACK_SOURCE_MISSING' })
    expect(await fs.readFile(destination, 'utf8')).toBe('previous')
    expect(await fs.readFile(path.join(source, 'style.tgz'), 'utf8')).toBe('original-style')
    expect(await fs.readdir(path.join(source, 'style'))).toEqual(['images', 'style.xml'])
  })

  test('never publishes a child archive when a later included package fails', async () => {
    await writeManifest(
      manifest(
        '',
        '<requiredpackages><requiredpackage file="child.tar">com.example.child</requiredpackage><requiredpackage file="missing.tar">com.example.missing</requiredpackage></requiredpackages>'
      )
    )
    await fs.mkdir(path.join(source, 'child'))
    await fs.writeFile(path.join(source, 'child', 'package.xml'), manifest('', '', 'com.example.child'))
    await expect(build()).rejects.toMatchObject({ code: 'INCLUDED_PACKAGE_NOT_FOUND' })
    expect(await fs.readdir(source)).toEqual(['child', 'package.xml'])
    expect(await fs.readdir(root)).toEqual(['source'])
  })

  test.skipIf(process.platform === 'win32')(
    'preserves restrictive permissions on an existing output',
    async () => {
      await writeManifest(manifest())
      await fs.writeFile(destination, 'previous-package', { mode: 0o600 })
      await build()
      expect((await fs.stat(destination)).mode & 0o777).toBe(0o600)
    }
  )

  test('rejects output paths that overlap package inputs', async () => {
    await writeManifest(manifest('<instruction type="file"/>'))
    await fs.mkdir(path.join(source, 'files'))
    await expect(build({ destination: path.join(source, 'files.tar') })).rejects.toMatchObject({
      code: 'DESTINATION_CONFLICT',
    })
  })

  test('detects output collisions through symlinked parent directories', async () => {
    await writeManifest(manifest('<instruction type="file"/>'))
    await fs.mkdir(path.join(source, 'files'))
    const alias = path.join(root, 'alias')
    await fs.symlink(source, alias, 'junction')
    await expect(build({ destination: path.join(alias, 'files.tar') })).rejects.toMatchObject({
      code: 'DESTINATION_CONFLICT',
    })
  })

  test('fails circular included packages without recursion or generated files', async () => {
    await writeManifest(
      manifest(
        '',
        '<requiredpackages><requiredpackage file="self.tar">com.example.secure</requiredpackage></requiredpackages>'
      )
    )
    await expect(build()).rejects.toMatchObject({ code: 'PACKAGE_CYCLE' })
    expect(await fs.readdir(source)).toEqual(['package.xml'])
  })

  test('packages literal @ filenames and empty directories safely', async () => {
    await writeManifest(
      manifest('<instruction type="script">@install.php</instruction><instruction type="template"/>')
    )
    await fs.writeFile(path.join(source, '@install.php'), '<?php')
    await fs.mkdir(path.join(source, 'templates'))
    await build()
    const entries = []
    await tar.t({ file: destination, onReadEntry: (entry) => entries.push(entry.path) })
    expect(entries.sort()).toEqual(['@install.php', 'package.xml', 'templates.tar'])
  })

  test('rejects paths that escape an unpacked style directory', async () => {
    await addStyle()
    await fs.writeFile(
      path.join(source, 'style', 'style.xml'),
      '<style><files><images>../images.tar</images></files></style>'
    )
    await writeManifest(manifest('<instruction type="style">style.tgz</instruction>'))
    await expect(build()).rejects.toMatchObject({ code: 'SOURCE_PATH_INVALID' })
    expect(await fs.readFile(path.join(source, 'style.tgz'), 'utf8')).toBe('original-style')
  })
})
