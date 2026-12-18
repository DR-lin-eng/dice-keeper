import assert from 'node:assert/strict'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { spawnSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'

const script = path.join(path.dirname(fileURLToPath(import.meta.url)), 'init-managed-qq-secrets.sh')
const directory = fs.mkdtempSync(path.join(os.tmpdir(), 'dice-managed-secrets-'))
const run = () => spawnSync('/bin/sh', [script], {
  env: { ...process.env, DICE_MANAGED_SECRET_DIR: directory },
  encoding: 'utf8'
})

try {
  const first = run()
  assert.equal(first.status, 0, first.stderr)
  const onebotPath = path.join(directory, 'onebot-token')
  const webuiPath = path.join(directory, 'napcat-webui-token')
  const onebot = fs.readFileSync(onebotPath, 'utf8').trimEnd()
  const webui = fs.readFileSync(webuiPath, 'utf8').trimEnd()
  assert.match(onebot, /^[0-9a-f]{64}$/)
  assert.match(webui, /^[0-9a-f]{64}$/)
  assert.notEqual(onebot, webui)

  const second = run()
  assert.equal(second.status, 0, second.stderr)
  assert.equal(fs.readFileSync(onebotPath, 'utf8').trimEnd(), onebot)
  assert.equal(fs.readFileSync(webuiPath, 'utf8').trimEnd(), webui)

  fs.chmodSync(onebotPath, 0o600)
  fs.writeFileSync(onebotPath, 'short\n')
  const repaired = run()
  assert.equal(repaired.status, 0, repaired.stderr)
  assert.match(fs.readFileSync(onebotPath, 'utf8').trimEnd(), /^[0-9a-f]{64}$/)
  assert.notEqual(fs.readFileSync(onebotPath, 'utf8').trimEnd(), 'short')
  assert.equal(fs.readFileSync(webuiPath, 'utf8').trimEnd(), webui)
} finally {
  fs.rmSync(directory, { recursive: true, force: true })
}
