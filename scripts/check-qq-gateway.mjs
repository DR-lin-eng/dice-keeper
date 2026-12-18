import assert from 'node:assert/strict'

const httpBase = process.env.QQ_MOCK_HTTP_URL ?? 'http://qq-mock:8092'
const websocketUrl = process.env.QQ_MOCK_WS_URL ?? 'ws://qq-mock:8093/gateway'

async function reset() {
  const response = await fetch(`${httpBase}/gateway/reset`, { method: 'POST' })
  assert.equal(response.status, 200)
}

function connect() {
  const socket = new WebSocket(websocketUrl)
  const queue = []
  const waiters = []
  const opened = new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error('QQ mock websocket open timed out')), 3_000)
    socket.addEventListener('open', () => {
      clearTimeout(timer)
      resolve()
    }, { once: true })
    socket.addEventListener('error', () => {
      clearTimeout(timer)
      reject(new Error('QQ mock websocket failed'))
    }, { once: true })
  })
  socket.addEventListener('message', event => {
    const payload = JSON.parse(String(event.data))
    const waiter = waiters.shift()
    if (waiter) waiter(payload)
    else queue.push(payload)
  })
  return {
    socket,
    opened,
    next() {
      if (queue.length) return Promise.resolve(queue.shift())
      return new Promise((resolve, reject) => {
        const timer = setTimeout(() => reject(new Error('QQ mock websocket message timed out')), 3_000)
        waiters.push(value => {
          clearTimeout(timer)
          resolve(value)
        })
      })
    },
  }
}

await reset()
const identify = connect()
await identify.opened
assert.equal((await identify.next()).op, 10)
identify.socket.send(JSON.stringify({ op: 2, d: { token: 'QQBot mock' } }))
assert.equal((await identify.next()).t, 'READY')
identify.socket.send(JSON.stringify({ op: 1, d: 1 }))
assert.equal((await identify.next()).op, 11)
identify.socket.close()

const resume = connect()
await resume.opened
assert.equal((await resume.next()).op, 10)
resume.socket.send(JSON.stringify({ op: 6, d: { session_id: 'mock-session', seq: 1 } }))
assert.equal((await resume.next()).t, 'RESUMED')
resume.socket.close()

const statsResponse = await fetch(`${httpBase}/gateway/stats`)
assert.equal(statsResponse.status, 200)
const stats = await statsResponse.json()
assert.deepEqual(stats, { connections: 2, identify: 1, resume: 1, heartbeats: 1 })
console.log('QQ mock gateway handshake, heartbeat and resume passed')
