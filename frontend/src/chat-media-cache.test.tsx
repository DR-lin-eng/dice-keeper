import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { ChatMediaCacheCard } from './App'
import type { User } from './types'

const admin:User={
  id:'11111111-1111-1111-1111-111111111111',
  username:'admin',
  display_name:'站点管理员',
  role:'admin',
  created_at:'2026-08-05T00:00:00Z',
}

function json(value:unknown){
  return new Response(JSON.stringify(value),{status:200,headers:{'content-type':'application/json'}})
}

function renderCard(user:User=admin){
  const client=new QueryClient({defaultOptions:{queries:{retry:false},mutations:{retry:false}}})
  return render(<QueryClientProvider client={client}><ChatMediaCacheCard user={user}/></QueryClientProvider>)
}

describe('chat media cache controls',()=>{
  beforeEach(()=>{document.cookie='dice_csrf=cache-token; path=/'})
  afterEach(()=>{cleanup();vi.unstubAllGlobals();vi.restoreAllMocks()})

  it('shows current usage and clears it only after confirmation',async()=>{
    const fetchMock=vi.fn(async(_input:RequestInfo|URL,init?:RequestInit)=>{
      if((init?.method??'GET')==='DELETE')return json({
        image_count:0,total_bytes:0,campaign_count:0,
        deleted_images:3,deleted_bytes:4096,affected_campaigns:2,
      })
      return json({image_count:3,total_bytes:4096,campaign_count:2})
    })
    vi.stubGlobal('fetch',fetchMock)
    const confirm=vi.spyOn(window,'confirm').mockReturnValueOnce(false).mockReturnValueOnce(true)
    renderCard()

    expect(await screen.findByText('3 张图片')).toBeVisible()
    expect(screen.getByText('4 KB · 2 个跑团')).toBeVisible()
    const clearButton=screen.getByRole('button',{name:'清空图片缓存'})
    fireEvent.click(clearButton)
    expect(fetchMock.mock.calls.some(([,init])=>init?.method==='DELETE')).toBe(false)

    fireEvent.click(clearButton)
    await waitFor(()=>expect(fetchMock).toHaveBeenCalledWith(
      '/api/v1/maintenance/chat-media',
      expect.objectContaining({method:'DELETE'}),
    ))
    expect(await screen.findByText('图片缓存已清空')).toBeVisible()
    expect(screen.getByText('删除 3 张图片，释放附件表 4 KB')).toBeVisible()
    expect(screen.getByText('0 张图片')).toBeVisible()
    expect(confirm).toHaveBeenCalledTimes(2)
  })

  it('is not available to keeper accounts',()=>{
    const fetchMock=vi.fn()
    vi.stubGlobal('fetch',fetchMock)
    renderCard({...admin,role:'keeper'})
    expect(screen.queryByText('团聊图片缓存')).not.toBeInTheDocument()
    expect(fetchMock).not.toHaveBeenCalled()
  })
})
