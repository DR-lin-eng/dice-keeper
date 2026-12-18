import http from 'node:http'

const completionId = 'mock-completion'

function json(response, status, value, headers = {}) {
  response.writeHead(status, { 'content-type': 'application/json', ...headers })
  response.end(JSON.stringify(value))
}

function contentFor(payload) {
  return payload.response_format?.type === 'json_object'
    ? JSON.stringify({ answer: '已完成数值分析。', suggestions: [] })
    : '已根据团聊整理。数值变化仍需 KP 确认。'
}

function streamCompletion(response, payload, content) {
  response.writeHead(200, {
    'content-type': 'text/event-stream; charset=utf-8',
    'cache-control': 'no-cache',
    connection: 'keep-alive',
  })
  const send = value => response.write(`data: ${JSON.stringify(value)}\n\n`)
  send({
    id: completionId,
    object: 'chat.completion.chunk',
    model: payload.model ?? 'mock-kp',
    choices: [{ index: 0, delta: { role: 'assistant' }, finish_reason: null }],
  })
  const midpoint = Math.max(1, Math.floor(content.length / 2))
  for (const part of [content.slice(0, midpoint), content.slice(midpoint)]) {
    if (!part) continue
    send({
      id: completionId,
      object: 'chat.completion.chunk',
      model: payload.model ?? 'mock-kp',
      choices: [{ index: 0, delta: { content: part }, finish_reason: null }],
    })
  }
  send({
    id: completionId,
    object: 'chat.completion.chunk',
    model: payload.model ?? 'mock-kp',
    choices: [{ index: 0, delta: {}, finish_reason: 'stop' }],
  })
  response.end('data: [DONE]\n\n')
}

http.createServer((request, response) => {
  if (request.method === 'GET' && request.url === '/health') {
    json(response, 200, { status: 'ok' })
    return
  }
  if (request.method !== 'POST' || request.url !== '/v1/chat/completions') {
    json(response, 404, { error: { message: 'not found' } })
    return
  }

  let body = ''
  request.setEncoding('utf8')
  request.on('data', chunk => { body += chunk })
  request.on('end', () => {
    let payload
    try {
      payload = JSON.parse(body || '{}')
    } catch {
      json(response, 400, { error: { message: 'invalid JSON' } })
      return
    }

    if (payload.model === 'mock-rate-limit') {
      json(response, 429, { error: { message: 'mock rate limit' } }, { 'retry-after': '1' })
      return
    }
    if (payload.model === 'mock-server-error') {
      json(response, 503, { error: { message: 'mock upstream unavailable' } })
      return
    }

    const content = contentFor(payload)
    if (payload.stream === true) {
      streamCompletion(response, payload, content)
      return
    }
    json(response, 200, {
      id: completionId,
      object: 'chat.completion',
      model: payload.model ?? 'mock-kp',
      choices: [{ index: 0, message: { role: 'assistant', content }, finish_reason: 'stop' }],
    })
  })
}).listen(8091, '0.0.0.0')
