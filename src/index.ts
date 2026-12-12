import { spawn } from 'node:child_process'
import path from 'node:path'
import { binary } from './native.js'

export interface RunnerOptions {
  pips: Record<string, string>
  source: string
  destination: string
  quiet: boolean
  cwd: string
}

export interface RunResult {
  filename: string
  path: string
  filesize: string
}

export async function run(options: Partial<RunnerOptions> = {}): Promise<RunResult> {
  const cwd = options.cwd ?? process.cwd()
  const request = JSON.stringify({
    source: path.resolve(cwd, options.source ?? '.'),
    destination: path.resolve(cwd, options.destination ?? '.'),
    pips: options.pips ?? {},
    quiet: options.quiet ?? false,
    color: Boolean(process.stdout.isTTY && !process.env.NO_COLOR),
  })
  const { status, stdout, stderr } = await new Promise<{
    status: number | null
    stdout: string
    stderr: string
  }>((resolve, reject) => {
    const child = spawn(binary, ['--api'], { windowsHide: true })
    let stdout = ''
    let stderr = ''
    child.on('error', reject)
    child.stdout.setEncoding('utf8').on('data', (chunk) => {
      stdout += chunk
    })
    child.stderr.setEncoding('utf8').on('data', (chunk) => {
      stderr += chunk
    })
    child.stdin.on('error', reject)
    child.on('close', (status) => resolve({ status, stdout, stderr }))
    child.stdin.end(request)
  })

  if (status !== 0) {
    let details
    try {
      details = JSON.parse(stderr).error
    } catch {
      throw new Error(stderr || `wspackager exited with status ${status}`)
    }
    throw Object.assign(new Error(details.message), details)
  }
  const { result, log } = JSON.parse(stdout)
  if (log) process.stdout.write(log)
  return result
}

export default { run }
