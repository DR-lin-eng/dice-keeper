import http from 'node:http'
import crypto from 'node:crypto'

const gatewayStats = { connections: 0, identify: 0, resume: 0, heartbeats: 0 }

async function readJson(request) {
  const chunks = []
  let length = 0
  for await (const chunk of request) {
    length += chunk.length
    if (length > 64 * 1024) throw new Error('request body is too large')
    chunks.push(chunk)
  }
  return JSON.parse(Buffer.concat(chunks).toString('utf8'))
}

function websocketFrame(opcode, value = '') {
  const payload = Buffer.from(value)
  let header
  if (payload.length < 126) {
    header = Buffer.from([0x80 | opcode, payload.length])
  } else if (payload.length <= 0xffff) {
    header = Buffer.alloc(4)
    header[0] = 0x80 | opcode
    header[1] = 126
    header.writeUInt16BE(payload.length, 2)
  } else {
    throw new Error('mock websocket frame is too large')
  }
  return Buffer.concat([header, payload])
}

function sendGatewayPayload(socket, payload) {
  socket.write(websocketFrame(0x1, JSON.stringify(payload)))
}

function consumeClientFrames(socket, onText) {
  let pending = Buffer.alloc(0)
  socket.on('data', chunk => {
    pending = Buffer.concat([pending, chunk])
    while (pending.length >= 2) {
      const opcode = pending[0] & 0x0f
      const masked = (pending[1] & 0x80) !== 0
      let length = pending[1] & 0x7f
      let offset = 2
      if (length === 126) {
        if (pending.length < 4) return
        length = pending.readUInt16BE(2)
        offset = 4
      } else if (length === 127) {
        socket.destroy()
        return
      }
      const maskLength = masked ? 4 : 0
      if (pending.length < offset + maskLength + length) return
      const mask = masked ? pending.subarray(offset, offset + 4) : null
      offset += maskLength
      const payload = Buffer.from(pending.subarray(offset, offset + length))
      pending = pending.subarray(offset + length)
      if (mask) {
        for (let index = 0; index < payload.length; index += 1) payload[index] ^= mask[index % 4]
      }
      if (opcode === 0x8) {
        socket.end(websocketFrame(0x8))
        return
      }
      if (opcode === 0x9) {
        socket.write(websocketFrame(0xA, payload))
        continue
      }
      if (opcode === 0x1) onText(payload.toString('utf8'))
    }
  })
}

const gateway = http.createServer()
gateway.on('upgrade', (request, socket) => {
  if (request.url !== '/gateway' || !request.headers['sec-websocket-key']) {
    socket.destroy()
    return
  }
  const accept = crypto
    .createHash('sha1')
    .update(`${request.headers['sec-websocket-key']}258EAFA5-E914-47DA-95CA-C5AB0DC85B11`)
    .digest('base64')
  socket.write([
    'HTTP/1.1 101 Switching Protocols',
    'Upgrade: websocket',
    'Connection: Upgrade',
    `Sec-WebSocket-Accept: ${accept}`,
    '',
    '',
  ].join('\r\n'))
  gatewayStats.connections += 1
  sendGatewayPayload(socket, { op: 10, d: { heartbeat_interval: 250 }, s: null, t: null })
  consumeClientFrames(socket, text => {
    let payload
    try {
      payload = JSON.parse(text)
    } catch {
      socket.end(websocketFrame(0x8))
      return
    }
    if (payload.op === 2) {
      gatewayStats.identify += 1
      sendGatewayPayload(socket, { op: 0, d: { session_id: 'mock-session' }, s: 1, t: 'READY' })
    } else if (payload.op === 6) {
      gatewayStats.resume += 1
      sendGatewayPayload(socket, { op: 0, d: {}, s: 2, t: 'RESUMED' })
    } else if (payload.op === 1) {
      gatewayStats.heartbeats += 1
      sendGatewayPayload(socket, { op: 11, d: null, s: null, t: null })
    }
  })
})
gateway.listen(8093, '0.0.0.0')

http.createServer(async (request, response) => {
  const url = new URL(request.url ?? '/', 'http://qq-mock')
  const send = (status, value, headers = {}) => {
    response.writeHead(status, { 'content-type': 'application/json', ...headers })
    response.end(JSON.stringify(value))
  }

  if (request.method === 'GET' && url.pathname === '/health') {
    send(gateway.listening ? 200 : 503, { status: gateway.listening ? 'ok' : 'starting' })
    return
  }
  if (url.searchParams.get('scenario') === 'rate-limit') {
    send(429, { message: 'mock rate limit' }, { 'retry-after': '1' })
    return
  }
  if (url.searchParams.get('scenario') === 'server-error') {
    send(503, { message: 'mock upstream unavailable' })
    return
  }
  if (request.method === 'POST' && url.pathname === '/app/getAppAccessToken') {
    send(200, { access_token: 'mock-access-token', expires_in: '7200' })
    return
  }
  if (request.method === 'GET' && url.pathname === '/gateway') {
    send(200, { url: 'ws://qq-mock:8093/gateway' })
    return
  }
  if (request.method === 'GET' && url.pathname === '/gateway/stats') {
    send(200, gatewayStats)
    return
  }
  if (request.method === 'POST' && url.pathname === '/gateway/reset') {
    Object.keys(gatewayStats).forEach(key => { gatewayStats[key] = 0 })
    send(200, gatewayStats)
    return
  }
  if (request.method === 'POST' && /\/v2\/groups\/[^/]+\/files$/.test(url.pathname)) {
    if (request.headers.authorization !== 'QQBot mock-access-token' || request.headers['x-union-appid'] !== 'mock') {
      send(401, { message: 'invalid authorization' })
      return
    }
    let body
    try {
      body = await readJson(request)
    } catch (error) {
      send(400, { message: error instanceof Error ? error.message : 'invalid JSON' })
      return
    }
    if (body?.file_type !== 1 || typeof body.file_data !== 'string' || body.file_data.length === 0 || body.srv_send_msg !== false) {
      send(400, { message: 'invalid image upload payload' })
      return
    }
    send(200, { file_uuid: 'mock-file-uuid', file_info: 'mock-file-info', ttl: 300 })
    return
  }
  if (request.method === 'POST' && /\/v2\/groups\/[^/]+\/messages$/.test(url.pathname)) {
    if (request.headers.authorization !== 'QQBot mock-access-token') {
      send(401, { message: 'invalid authorization' })
      return
    }
    if (request.headers['x-union-appid'] !== 'mock') {
      send(400, { message: 'invalid X-Union-Appid' })
      return
    }

    let body
    try {
      body = await readJson(request)
    } catch (error) {
      send(400, { message: error instanceof Error ? error.message : 'invalid JSON' })
      return
    }
    const validText = body?.msg_type === 0 && typeof body.content === 'string'
    const validMedia = body?.msg_type === 7 && typeof body.content === 'string' && typeof body.media?.file_info === 'string'
    if (body === null || typeof body !== 'object' || Array.isArray(body) || (!validText && !validMedia)) {
      send(400, { message: 'invalid text or media message payload' })
      return
    }
    if ('msg_id' in body && typeof body.msg_id !== 'string') {
      send(400, { message: 'msg_id must be a string when provided' })
      return
    }
    if ('msg_seq' in body && (!Number.isInteger(body.msg_seq) || body.msg_seq < 0)) {
      send(400, { message: 'msg_seq must be a non-negative integer when provided' })
      return
    }

    const groupId = url.pathname.split('/')[3]
    if (groupId === 'permission-denied') {
      send(
        400,
        { err_code: 40034105, message: '主动消息发送失败，无权限', trace_id: 'mock-trace' },
        { 'X-Tps-Trace-ID': 'mock-trace' },
      )
      return
    }
    send(200, { id: 'mock-message-id', timestamp: '2026-01-01T00:00:00.000Z' })
    return
  }
  send(404, { message: 'not found' })
}).listen(8092, '0.0.0.0')
