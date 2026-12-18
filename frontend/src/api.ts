const API = '/api/v1'

function cookie(name:string) {
  return document.cookie.split(';').map(v => v.trim().split('=')).find(([key]) => key === name)?.[1] ?? ''
}

export class ApiError extends Error {
  constructor(public status:number, message:string) { super(message) }
}

async function responseError(response:Response) {
  const payload = await response.json().catch(() => null) as {error?:{message?:string}} | null
  return new ApiError(response.status, payload?.error?.message ?? response.statusText)
}

function downloadFileName(disposition:string|null, fallback:string) {
  if (!disposition) return fallback
  const encoded = disposition.match(/filename\*\s*=\s*UTF-8''([^;]+)/i)?.[1]
  const quoted = disposition.match(/filename\s*=\s*"([^"]+)"/i)?.[1]
  const plain = disposition.match(/filename\s*=\s*([^;\s]+)/i)?.[1]
  let value = encoded ?? quoted ?? plain
  if (!value) return fallback
  value = value.trim().replace(/^"|"$/g, '')
  if (encoded) {
    try { value = decodeURIComponent(value) } catch { return fallback }
  }
  const safe = value.replace(/[\\/\u0000-\u001f\u007f]/g, '_')
  return safe || fallback
}

export async function api<T>(path:string, init:RequestInit = {}):Promise<T> {
  const method = init.method?.toUpperCase() ?? 'GET'
  const headers = new Headers(init.headers)
  if (init.body && !headers.has('content-type')) headers.set('content-type', 'application/json')
  if (!['GET','HEAD'].includes(method)) headers.set('x-csrf-token', cookie('dice_csrf'))
  const response = await fetch(`${API}${path}`, { ...init, headers, credentials: 'include' })
  if (!response.ok) throw await responseError(response)
  if (response.status === 204) return undefined as T
  return response.json() as Promise<T>
}

export async function downloadApiFile(path:string, fallbackFileName:string) {
  const response = await fetch(`${API}${path}`, { credentials:'include' })
  if (!response.ok) throw await responseError(response)
  const fileName = downloadFileName(response.headers.get('content-disposition'), fallbackFileName)
  const url = URL.createObjectURL(await response.blob())
  const anchor = document.createElement('a')
  anchor.href = url
  anchor.download = fileName
  anchor.style.display = 'none'
  document.body.append(anchor)
  try { anchor.click() } finally { anchor.remove(); URL.revokeObjectURL(url) }
  return fileName
}

export async function streamAi(payload:object, onToken:(token:string)=>void) {
  const response = await fetch(`${API}/ai/chat`, {
    method:'POST', credentials:'include',
    headers:{'content-type':'application/json','x-csrf-token':cookie('dice_csrf')},
    body:JSON.stringify(payload),
  })
  if (!response.ok || !response.body) throw new ApiError(response.status, 'AI 请求失败')
  const reader = response.body.getReader(); const decoder = new TextDecoder(); let buffer = ''
  for (;;) {
    const {done,value} = await reader.read(); if (done) break
    buffer += decoder.decode(value,{stream:true})
    const events = buffer.split('\n\n'); buffer = events.pop() ?? ''
    for (const raw of events) {
      const type = raw.split('\n').find(v=>v.startsWith('event:'))?.slice(6).trim()
      const data = raw.split('\n').filter(v=>v.startsWith('data:')).map(v=>v.slice(5).trimStart()).join('\n')
      if (type === 'token') onToken(data)
    }
  }
}
