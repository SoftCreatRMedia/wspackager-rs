import { fileURLToPath } from 'node:url'

const suffix = process.platform === 'win32' ? '.exe' : ''
export const binary = fileURLToPath(
  new URL(`../native/wspackager-${process.platform}-${process.arch}${suffix}`, import.meta.url)
)
