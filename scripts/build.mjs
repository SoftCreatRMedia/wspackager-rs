import { spawnSync } from 'node:child_process'
import { chmodSync, copyFileSync, mkdirSync } from 'node:fs'
import { join } from 'node:path'

const triples = {
  linux: 'unknown-linux-musl',
  win32: 'pc-windows-msvc',
  darwin: 'apple-darwin',
}
const suffix = process.platform === 'win32' ? '.exe' : ''
const distribution = process.argv.includes('--distribution')
const release = distribution || process.argv.includes('--release')
const arches = distribution ? ['x64', 'arm64'] : [process.arch]
mkdirSync('native', { recursive: true })

for (const arch of arches) {
  const name = `wspackager-${process.platform}-${arch}${suffix}`
  const target = distribution
    ? `${arch === 'arm64' ? 'aarch64' : 'x86_64'}-${triples[process.platform]}`
    : undefined
  const args = ['build', '--locked']
  if (release) args.push('--release')
  if (target) {
    args.push('--target', target)
    const prefix = 'CARGO_TARGET_' + target.toUpperCase().replaceAll('-', '_')
    if (process.platform === 'linux') process.env[prefix + '_LINKER'] = 'rust-lld'
    if (process.platform === 'win32') process.env[prefix + '_RUSTFLAGS'] = '-Ctarget-feature=+crt-static'
  }
  // Cargo reports the executable even with a custom target directory or profile.
  const child = spawnSync('cargo', [...args, '--message-format=json-render-diagnostics'], {
    encoding: 'utf8',
    stdio: ['ignore', 'pipe', 'inherit'],
    maxBuffer: 16 * 1024 * 1024,
  })
  if (child.error) throw child.error
  if (child.status !== 0) process.exit(child.status ?? 1)
  const artifact = child.stdout
    .trim()
    .split('\n')
    .map((line) => JSON.parse(line))
    .find((item) => item.target?.name === 'wspackager' && item.executable)
  if (!artifact) throw new Error('Cargo did not produce the wspackager binary')
  const output = join('native', name)
  copyFileSync(artifact.executable, output)
  chmodSync(output, 0o755)
}
