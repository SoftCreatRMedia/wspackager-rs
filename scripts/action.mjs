import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { appendFileSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'

const { version } = JSON.parse(readFileSync(new URL('../package.json', import.meta.url), 'utf8'))
const name = `wspackager-${process.platform}-${process.arch}${process.platform === 'win32' ? '.exe' : ''}`
const api = 'https://api.github.com/repos/SoftCreatRMedia/wspackager-rs/releases'
const limit = 64 * 1024 * 1024

// The action and the CLI always use the same release. Never run a floating latest asset.
export async function build(env, request = fetch) {
  async function get(endpoint, accept) {
    const headers = { Accept: accept }
    if (env.WSP_TOKEN) headers.Authorization = `Bearer ${env.WSP_TOKEN}`
    const response = await request(`${api}/${endpoint}`, { headers, signal: AbortSignal.timeout(60000) })
    if (!response.ok)
      throw new Error(
        `Could not fetch wspackager v${version} (${response.status}). Check the published GitHub Release.`
      )
    return response
  }
  const release = await (await get(`tags/v${version}`, 'application/vnd.github+json')).json()
  const asset = release.assets.find((a) => a.name === name)
  if (
    release.tag_name !== 'v' + version ||
    release.draft ||
    !Number.isSafeInteger(asset?.id) ||
    !(asset.size > 0 && asset.size <= limit)
  ) {
    throw new Error(`Missing or invalid release asset ${name}`)
  }
  const data = Buffer.from(await (await get(`assets/${asset.id}`, 'application/octet-stream')).arrayBuffer())
  const digest = 'sha256:' + createHash('sha256').update(data).digest('hex')
  if (data.length !== asset.size || digest !== asset.digest)
    throw new Error(`Invalid SHA-256 or size for ${name}`)
  const dir = mkdtempSync(join(env.RUNNER_TEMP || tmpdir(), 'wspackager-'))
  try {
    const exe = join(dir, name)
    writeFileSync(exe, data, { mode: 0o700, flag: 'wx' })
    const args = [
      '--json',
      '--source=' + (env.WSP_SOURCE || '.'),
      '--destination=' + (env.WSP_DESTINATION || '.'),
    ]
    for (const pip of (env.WSP_PIP || '')
      .split(/\r?\n/)
      .map((s) => s.trim())
      .filter(Boolean))
      args.push('--pip=' + pip)
    const childEnv = { ...process.env }
    delete childEnv.WSP_TOKEN
    const { ok, result } = JSON.parse(
      execFileSync(exe, args, { env: childEnv, encoding: 'utf8', stdio: ['ignore', 'pipe', 'inherit'] })
    )
    if (!ok) throw new Error('Package creation failed')
    for (const key of ['path', 'filename', 'filesize']) {
      if (typeof result[key] !== 'string' || /[\r\n]/.test(result[key]))
        throw new Error('Invalid packager output')
      appendFileSync(env.GITHUB_OUTPUT, `${key}=${result[key]}\n`)
    }
    console.log(`Built ${result.filename} (${result.filesize})`)
  } finally {
    rmSync(dir, { recursive: true, force: true })
  }
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  await build(process.env)
}
