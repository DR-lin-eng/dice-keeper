import assert from 'node:assert/strict'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { spawnSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'

const script = path.join(path.dirname(fileURLToPath(import.meta.url)), 'napcat-managed-config.sh')
const directory = fs.mkdtempSync(path.join(os.tmpdir(), 'dice-napcat-config-'))
const secretDirectory = fs.mkdtempSync(path.join(os.tmpdir(), 'dice-napcat-secrets-'))

try {
  fs.writeFileSync(path.join(directory, 'onebot11_12345.json'), '{}')
  const onebotToken = 'managed-onebot-test-token-1234567890'
  const webuiToken = 'managed-webui-test-token-0987654321'
  const result = spawnSync('bash', [script], {
    env: {
      ...process.env,
      DICE_NAPCAT_CONFIG_DIR: directory,
      ONEBOT_ACCESS_TOKEN: onebotToken,
      NAPCAT_WEBUI_TOKEN: webuiToken,
      NAPCAT_REVERSE_WS_URL: 'ws://app:8080/integrations/onebot/v11/ws?managed=1&slot=1'
    },
    encoding: 'utf8'
  })
  assert.equal(result.status, 0, result.stderr)

  const onebot = JSON.parse(fs.readFileSync(path.join(directory, 'onebot11.json'), 'utf8'))
  const account = JSON.parse(fs.readFileSync(path.join(directory, 'onebot11_12345.json'), 'utf8'))
  const webui = JSON.parse(fs.readFileSync(path.join(directory, 'webui.json'), 'utf8'))
  assert.deepEqual(onebot.network.websocketServers, [])
  assert.equal(
    onebot.network.websocketClients[0].url,
    'ws://app:8080/integrations/onebot/v11/ws?managed=1&slot=1'
  )
  assert.equal(onebot.network.websocketClients[0].token, onebotToken)
  assert.equal(onebot.enableLocalFile2Url, true)
  assert.deepEqual(account, onebot)
  assert.equal(webui.host, '0.0.0.0')
  assert.equal(webui.port, 6099)
  assert.equal(webui.token, webuiToken)

  const fileOnebotToken = 'file-onebot-test-token-123456789012345'
  const fileWebuiToken = 'file-webui-test-token-1234567890123456'
  const onebotTokenFile = path.join(secretDirectory, 'onebot-token')
  const webuiTokenFile = path.join(secretDirectory, 'napcat-webui-token')
  fs.writeFileSync(onebotTokenFile, `${fileOnebotToken}\n`)
  fs.writeFileSync(webuiTokenFile, `${fileWebuiToken}\n`)
  const fromFiles = spawnSync('bash', [script], {
    env: {
      ...process.env,
      DICE_NAPCAT_CONFIG_DIR: directory,
      ONEBOT_ACCESS_TOKEN: '',
      ONEBOT_ACCESS_TOKEN_FILE: onebotTokenFile,
      NAPCAT_WEBUI_TOKEN: '',
      NAPCAT_WEBUI_TOKEN_FILE: webuiTokenFile,
      NAPCAT_REVERSE_WS_URL: 'ws://app:8080/integrations/onebot/v11/ws?managed=1&slot=2'
    },
    encoding: 'utf8'
  })
  assert.equal(fromFiles.status, 0, fromFiles.stderr)
  const fileOnebot = JSON.parse(fs.readFileSync(path.join(directory, 'onebot11.json'), 'utf8'))
  const fileWebui = JSON.parse(fs.readFileSync(path.join(directory, 'webui.json'), 'utf8'))
  assert.equal(
    fileOnebot.network.websocketClients[0].url,
    'ws://app:8080/integrations/onebot/v11/ws?managed=1&slot=2'
  )
  assert.equal(fileOnebot.network.websocketClients[0].token, fileOnebotToken)
  assert.equal(fileOnebot.enableLocalFile2Url, true)
  assert.equal(fileWebui.token, fileWebuiToken)

  const rejected = spawnSync('bash', [script], {
    env: { ...process.env, DICE_NAPCAT_CONFIG_DIR: directory, ONEBOT_ACCESS_TOKEN: 'short' },
    encoding: 'utf8'
  })
  assert.notEqual(rejected.status, 0)
} finally {
  fs.rmSync(directory, { recursive: true, force: true })
  fs.rmSync(secretDirectory, { recursive: true, force: true })
}
