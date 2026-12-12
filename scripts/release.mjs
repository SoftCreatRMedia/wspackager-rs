import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { binaries, installers } from './assets.mjs'

const stable = /^v(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/
const hash = (data) => createHash('sha256').update(data).digest('hex')

function releaseFiles(dir) {
  const sums = readFileSync(join(dir, 'SHA256SUMS'), 'utf8').split('\n')
  const files = new Map()
  let manifest = ''
  for (const [folder, names] of [
    ['native', binaries],
    ['dist', installers],
  ]) {
    for (const name of names) {
      const path = join(dir, folder, name)
      const bytes = readFileSync(path)
      const digest = hash(bytes)
      if (!bytes.length || !sums.includes(`${digest}  ${folder}/${name}`)) {
        throw new Error(`Invalid CI artifact: ${name}`)
      }
      files.set(name, { path, digest: 'sha256:' + digest })
      // Release downloads are flat, unlike the combined CI artifact.
      manifest += `${digest}  ${name}\n`
    }
  }
  const path = join(dir, 'release', 'SHA256SUMS')
  mkdirSync(join(dir, 'release'), { recursive: true })
  writeFileSync(path, manifest)
  files.set('SHA256SUMS', { path, digest: 'sha256:' + hash(manifest) })
  return files
}

function gh(...args) {
  return execFileSync('gh', args, { encoding: 'utf8', maxBuffer: 32 * 1024 * 1024 })
}

export function publish({ tag, sha, version, dir }, run = gh) {
  const [base, ...suffix] = tag.split('-')
  const major = stable.exec(base)?.[1]
  // Cargo validates the version, and CI compares the built CLI with package.json.
  if (!major || tag !== 'v' + version || (suffix.length && !/^[0-9A-Za-z.-]+$/.test(suffix.join('-')))) {
    throw new Error(`Expected the version tag v${version}, got ${tag}`)
  }
  const prerelease = suffix.length > 0
  const files = releaseFiles(dir)
  const api = (path, ...args) => JSON.parse(run('api', 'repos/{owner}/{repo}/' + path, ...args))
  const checkTag = () => {
    if (api('commits/refs/tags/' + tag).sha !== sha) throw new Error(`Tag ${tag} moved during the build`)
  }
  checkTag()
  const releases = api('releases?per_page=100', '--paginate', '--slurp').flat()
  const existing = releases.find((r) => r.tag_name === tag)
  const newer = releases.filter(
    (r) =>
      !r.draft &&
      !r.prerelease &&
      stable.test(r.tag_name) &&
      r.tag_name.localeCompare(tag, 'en', { numeric: true }) > 0
  )
  const alias = 'v' + major
  const view = () =>
    JSON.parse(run('release', 'view', tag, '--json', 'assets,isDraft,isImmutable,isPrerelease,tagName'))

  if (!existing) {
    run(
      'release',
      'create',
      tag,
      '--verify-tag',
      '--target',
      sha,
      '--generate-notes',
      '--draft',
      '--prerelease=' + prerelease
    )
  }
  // Creating a tag in GitHub's release editor can publish the release before CI finishes.
  // Only append missing files. Never overwrite an asset or edit an existing publication.
  let release = view()
  const verify = () => {
    if (release.tagName !== tag || release.isPrerelease !== prerelease) throw new Error('Wrong release type')
    for (const asset of release.assets) {
      if (!files.has(asset.name) || files.get(asset.name).digest !== asset.digest) {
        throw new Error(`Unexpected file or digest for ${asset.name}`)
      }
    }
    return [...files].filter(([name]) => !release.assets.some((a) => a.name === name))
  }
  const missing = verify()
  if (missing.length) {
    if (release.isImmutable) {
      throw new Error(`Cannot attach missing assets to immutable release ${tag}. Publish a new version.`)
    }
    run('release', 'upload', tag, ...missing.map(([, file]) => file.path))
    release = view()
    const remaining = verify()
    if (remaining.length) {
      throw new Error(`Missing release assets for ${tag}: ${remaining.map(([name]) => name).join(', ')}`)
    }
  }
  checkTag()
  if (release.isDraft) {
    run('release', 'edit', tag, '--verify-tag', '--draft=false', '--latest=' + (!prerelease && !newer.length))
  }

  if (prerelease || newer.some((r) => r.tag_name.startsWith(alias + '.'))) return
  const ref = 'tags/' + alias
  const current = api('git/matching-refs/' + ref).find((r) => r.ref === 'refs/' + ref)
  if (!current) {
    api('git/refs', '-f', 'ref=refs/' + ref, '-f', 'sha=' + sha)
  } else if (current.object.sha !== sha) {
    api('git/refs/' + ref, '--method', 'PATCH', '-F', 'force=true', '-f', 'sha=' + sha)
  }
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const { GITHUB_REF_NAME: tag, GITHUB_SHA: sha } = process.env
  const { version } = JSON.parse(readFileSync('package.json', 'utf8'))
  publish({ tag, sha, version, dir: 'artifact' })
}
