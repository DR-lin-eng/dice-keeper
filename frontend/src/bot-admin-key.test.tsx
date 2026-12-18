import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { BotAdminKeyCard } from './App'
import type { User } from './types'

const owner:User={
  id:'11111111-1111-1111-1111-111111111111',
  username:'owner',
  display_name:'站点所有者',
  role:'owner',
  created_at:'2026-08-04T00:00:00Z',
}

function renderCard(){
  const client=new QueryClient({defaultOptions:{queries:{retry:false},mutations:{retry:false}}})
  return render(<QueryClientProvider client={client}><BotAdminKeyCard/></QueryClientProvider>)
}

function json(value:unknown){
  return new Response(JSON.stringify(value),{status:200,headers:{'content-type':'application/json'}})
}

describe('Bot administrator key card',()=>{
  beforeEach(()=>{document.cookie='dice_csrf=test-token; path=/'})
  afterEach(()=>{cleanup();vi.unstubAllGlobals();vi.restoreAllMocks()})

  it('gets a one-time key and only reveals its plaintext in the current mount',async()=>{
    const key='generated-private-bot-admin-key'
    let available=false
    const fetchMock=vi.fn(async(input:RequestInfo|URL,init?:RequestInit)=>{
      const url=String(input)
      if(url.endsWith('/auth/me'))return json({user:owner})
      if(url.endsWith('/bot-admin/key')&&init?.method==='POST'){
        available=true
        return json({available:true,issued_at:'2026-08-04T01:00:00Z',grant_count:0,key})
      }
      if(url.endsWith('/bot-admin/key'))return json({available,issued_at:available?'2026-08-04T01:00:00Z':null,grant_count:0})
      throw new Error('unexpected request: '+url)
    })
    vi.stubGlobal('fetch',fetchMock)

    const first=renderCard()
    expect(await screen.findByText('尚未获取授权 Key')).toBeVisible()
    expect(screen.queryByText(`auth ${key}`)).not.toBeInTheDocument()
    fireEvent.click(screen.getByRole('button',{name:'获取 Key'}))

    expect(await screen.findByText(`auth ${key}`)).toBeVisible()
    expect(screen.getByText('授权 Key 待使用')).toBeVisible()
    expect(fetchMock).toHaveBeenCalledWith(
      '/api/v1/bot-admin/key',
      expect.objectContaining({method:'POST'}),
    )

    first.unmount()
    renderCard()
    expect(await screen.findByText('授权 Key 待使用')).toBeVisible()
    expect(screen.queryByText(`auth ${key}`)).not.toBeInTheDocument()
  })

  it('calls the action get a new key and confirms only when an unused key exists',async()=>{
    const key='rotated-private-bot-admin-key'
    const confirm=vi.spyOn(window,'confirm').mockReturnValue(true)
    const fetchMock=vi.fn(async(input:RequestInfo|URL,init?:RequestInit)=>{
      const url=String(input)
      if(url.endsWith('/auth/me'))return json({user:owner})
      if(url.endsWith('/bot-admin/key')&&init?.method==='POST'){
        return json({available:true,issued_at:'2026-08-04T02:00:00Z',grant_count:2,key})
      }
      if(url.endsWith('/bot-admin/key'))return json({available:true,issued_at:'2026-08-04T01:00:00Z',grant_count:2})
      throw new Error('unexpected request: '+url)
    })
    vi.stubGlobal('fetch',fetchMock)

    renderCard()
    expect(screen.queryByRole('button',{name:'轮换 Key'})).not.toBeInTheDocument()
    fireEvent.click(await screen.findByRole('button',{name:'获取新的 Key'}))

    expect(confirm).toHaveBeenCalledWith('获取新 Key 后，当前未使用的 Key 将立即失效，确认继续？')
    expect(await screen.findByText(`auth ${key}`)).toBeVisible()
    expect(screen.getByText('2 个已认证身份', {exact:false})).toBeVisible()
    await waitFor(()=>expect(fetchMock.mock.calls.filter(([input,init])=>String(input).endsWith('/bot-admin/key')&&init?.method==='POST')).toHaveLength(1))
  })

  it('gets a new key without a rotation warning after the previous key was consumed',async()=>{
    const key='next-private-bot-admin-key'
    const confirm=vi.spyOn(window,'confirm')
    let available=false
    const fetchMock=vi.fn(async(input:RequestInfo|URL,init?:RequestInit)=>{
      const url=String(input)
      if(url.endsWith('/auth/me'))return json({user:owner})
      if(url.endsWith('/bot-admin/key')&&init?.method==='POST'){
        available=true
        return json({available:true,issued_at:'2026-08-04T03:00:00Z',grant_count:1,key})
      }
      if(url.endsWith('/bot-admin/key'))return json({available,issued_at:available?'2026-08-04T03:00:00Z':null,grant_count:1})
      throw new Error('unexpected request: '+url)
    })
    vi.stubGlobal('fetch',fetchMock)

    renderCard()
    expect(await screen.findByText('当前没有可用授权 Key')).toBeVisible()
    fireEvent.click(screen.getByRole('button',{name:'获取新的 Key'}))

    expect(confirm).not.toHaveBeenCalled()
    expect(await screen.findByText(`auth ${key}`)).toBeVisible()
    expect(screen.getByText('请立即使用此一次性 Key')).toBeVisible()
  })
})
