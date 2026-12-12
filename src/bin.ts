#!/usr/bin/env node
import { spawnSync } from 'node:child_process'
import { binary } from './native.js'

const child = spawnSync(binary, process.argv.slice(2), {
  stdio: 'inherit',
  env: { ...process.env, WSPACKAGER_NPM: '1' },
  windowsHide: true,
})
if (child.error) console.error(child.error.message)
process.exitCode = child.status ?? 1
