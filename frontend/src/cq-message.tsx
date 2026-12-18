import { useEffect, useState, type ReactNode } from 'react'
import type { ChatMessageMedia } from './types'

type CqMessagePart =
  | { kind: 'text'; value: string }
  | { kind: 'image'; value?: string; sourceFile: string }

const cqTagPattern = /\[CQ:([a-zA-Z0-9_-]+)((?:,[^\]]*)?)\]/g

// Decode only the escapes defined by OneBot. React still renders the result
// as text, so CQ content can never become HTML.
function decodeCqValue(value: string): string {
  return value.replace(/&amp;|&#44;|&#91;|&#93;/g, (escape) => {
    switch (escape) {
      case '&amp;': return '&'
      case '&#44;': return ','
      case '&#91;': return '['
      case '&#93;': return ']'
      default: return escape
    }
  })
}

function parseCqAttributes(fragment: string): Record<string, string> {
  const attributes: Record<string, string> = {}
  for (const item of fragment.split(',').slice(1)) {
    const separator = item.indexOf('=')
    if (separator < 1) continue
    const key = item.slice(0, separator).trim().toLowerCase()
    if (!key) continue
    attributes[key] = decodeCqValue(item.slice(separator + 1))
  }
  return attributes
}

function isTrustedImageUrl(value: string): boolean {
  try {
    const url = new URL(value)
    const hostname = url.hostname.toLowerCase()
    const trustedHost = hostname === 'qpic.cn'
      || hostname.endsWith('.qpic.cn')
      || hostname === 'qq.com'
      || hostname.endsWith('.qq.com')
    return url.protocol === 'https:'
      && trustedHost
      && !url.username
      && !url.password
      && !url.port
  } catch {
    return false
  }
}

function isSafeImageFile(value: string): boolean {
  const lower=value.toLowerCase()
  return value.length>0
    && value.length<=2048
    && !/[\u0000-\u001f\u007f]/.test(value)
    && !lower.startsWith('file:')
    && !lower.startsWith('base64:')
}

export function parseCqMessage(content: string): CqMessagePart[] {
  const parts: CqMessagePart[] = []
  let cursor = 0
  cqTagPattern.lastIndex = 0

  for (const match of content.matchAll(cqTagPattern)) {
    const start = match.index ?? 0
    const raw = match[0]
    if (start > cursor) parts.push({ kind: 'text', value: content.slice(cursor, start) })

    const tag = match[1].toLowerCase()
    const attributes = parseCqAttributes(match[2] ?? '')
    const imageUrl = attributes.url && isTrustedImageUrl(attributes.url)
      ? attributes.url
      : undefined
    const sourceFile = attributes.file && isSafeImageFile(attributes.file)
      ? attributes.file
      : imageUrl
    if (tag === 'image' && sourceFile) {
      parts.push({ kind: 'image', value: imageUrl, sourceFile })
    } else {
      // Keep unsupported or unsafe CQ tags visible in the history.
      parts.push({ kind: 'text', value: raw })
    }
    cursor = start + raw.length
  }

  if (cursor < content.length) parts.push({ kind: 'text', value: content.slice(cursor) })
  return parts.length ? parts : [{ kind: 'text', value: content }]
}

function ChatImage({src,fallback}:{src?:string;fallback?:string}) {
  const [failed,setFailed]=useState(false)
  const [usingFallback,setUsingFallback]=useState(false)
  useEffect(()=>{setFailed(false);setUsingFallback(false)},[src,fallback])
  const active=usingFallback?fallback:src
  if(!active||failed)return <span className="chat-cq-image-unavailable">图片已失效或尚未缓存</span>
  return <img
    className="chat-cq-image"
    src={active}
    alt="群聊图片"
    loading="lazy"
    decoding="async"
    referrerPolicy="no-referrer"
    onError={()=>{if(!usingFallback&&fallback)setUsingFallback(true);else setFailed(true)}}
  />
}

export function CqMessage({
  content,media=[],campaignId,messageId,
}:{
  content:string
  media?:ChatMessageMedia[]
  campaignId?:string
  messageId?:string
}): ReactNode {
  const cached=new Map(media.map(item=>[item.source_file,item]))
  const pathCampaignId=window.location.pathname.match(/^\/campaigns\/([0-9a-f-]{36})(?:\/|$)/i)?.[1]
  const activeCampaignId=campaignId??pathCampaignId
  return <>{parseCqMessage(content).map((part,index)=>{
    if(part.kind==='text')return <span className="chat-cq-text" key={'text-'+index}>{part.value}</span>
    const asset=cached.get(part.sourceFile)
    const source=asset&&activeCampaignId&&messageId
      ? `/api/v1/campaigns/${activeCampaignId}/messages/${messageId}/media/${asset.id}`
      : activeCampaignId
        ? `/api/v1/campaigns/${activeCampaignId}/chat-media?source_file=${encodeURIComponent(part.sourceFile)}`
        : part.value
    return <ChatImage key={'image-'+index} src={source} fallback={source===part.value?undefined:part.value}/>
  })}</>
}
