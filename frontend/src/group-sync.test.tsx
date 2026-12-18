import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { GroupSyncAction } from './App'
import type { BotConnection } from './types'

const oneBot:BotConnection={id:'11111111-1111-1111-1111-111111111111',name:'NapCat 主连接',kind:'one_bot11',enabled:true,status:'connected'}
const official:BotConnection={id:'22222222-2222-2222-2222-222222222222',name:'QQ 官方机器人',kind:'qq_official',enabled:true,status:'connected'}

function renderAction(connections:BotConnection[]){
  const client=new QueryClient({defaultOptions:{queries:{retry:false},mutations:{retry:false}}})
  return render(<QueryClientProvider client={client}><GroupSyncAction connections={connections}/></QueryClientProvider>)
}

describe('group synchronization',()=>{
  beforeEach(()=>{document.cookie='dice_csrf=test-token; path=/'})
  afterEach(()=>{cleanup();vi.unstubAllGlobals();vi.restoreAllMocks()})

  it('shows the QQ official observed-event limitation before previewing',()=>{
    renderAction([official])
    fireEvent.click(screen.getByRole('button',{name:'同步已加入的群'}))
    const dialog=screen.getByRole('dialog',{name:'同步机器人群列表'})
    expect(within(dialog).getByText('QQ 官方群列表能力有限')).toBeVisible()
    expect(within(dialog).getByText(/不保证返回完整群列表/)).toBeVisible()
  })

  it('selects OneBot candidates and imports them with the chosen rule pack',async()=>{
    const fetchMock=vi.fn(async(input:RequestInfo|URL,init?:RequestInit)=>{
      const url=String(input)
      if(url.endsWith('/groups/sync/preview'))return new Response(JSON.stringify({
        connection:{id:oneBot.id,name:oneBot.name,kind:'one_bot11'},
        capability:{mode:'live_list',message:'已通过 OneBot 获取当前群列表。'},
        candidates:[
          {external_id:'10001',name:'雾港调查局',member_count:8,transport_kind:'one_bot11',source:'onebot_api',last_seen_at:'2026-07-29T00:00:00Z',already_imported:false,imported_group_id:null},
          {external_id:'10002',name:'旧日档案馆',member_count:12,transport_kind:'one_bot11',source:'onebot_api',last_seen_at:'2026-07-29T00:00:00Z',already_imported:false,imported_group_id:null},
          {external_id:'10003',name:'已配置群',member_count:5,transport_kind:'one_bot11',source:'onebot_api',last_seen_at:'2026-07-29T00:00:00Z',already_imported:true,imported_group_id:'33333333-3333-3333-3333-333333333333'},
        ],
      }),{status:200,headers:{'content-type':'application/json'}})
      if(url.endsWith('/groups/sync/import'))return new Response(JSON.stringify({connection_id:oneBot.id,transport_kind:'one_bot11',imported:[{id:'44444444-4444-4444-4444-444444444444',name:'雾港调查局',external_id:'10001',transport_kind:'one_bot11',rule_pack:'coc6'}],skipped_existing:['10003'],skipped_missing:[]}),{status:200,headers:{'content-type':'application/json'}})
      throw new Error('unexpected request: '+url)
    })
    vi.stubGlobal('fetch',fetchMock)
    renderAction([oneBot])
    fireEvent.click(screen.getByRole('button',{name:'同步已加入的群'}))
    const dialog=screen.getByRole('dialog',{name:'同步机器人群列表'})
    fireEvent.change(within(dialog).getByLabelText('导入群的默认规则'),{target:{value:'coc6'}})
    fireEvent.click(within(dialog).getByRole('button',{name:'读取可同步群'}))
    await within(dialog).findByText('雾港调查局')
    expect(within(dialog).getByText('实时群列表')).toBeVisible()
    expect(within(dialog).getByRole('button',{name:'导入 0 个群'})).toBeDisabled()
    fireEvent.change(within(dialog).getByLabelText('搜索同步候选群'),{target:{value:'10002'}})
    expect(within(dialog).getByText('旧日档案馆')).toBeVisible()
    expect(within(dialog).queryByText('雾港调查局')).not.toBeInTheDocument()
    fireEvent.change(within(dialog).getByLabelText('搜索同步候选群'),{target:{value:''}})
    fireEvent.click(within(dialog).getByRole('button',{name:'全选未导入'}))
    expect(within(dialog).getByRole('button',{name:'导入 2 个群'})).toBeEnabled()
    fireEvent.click(within(dialog).getByRole('button',{name:'导入 2 个群'}))
    await within(dialog).findByText('同步完成')
    expect(within(dialog).getByText(/已导入 1 个群/)).toBeVisible()
    const importCall=fetchMock.mock.calls.find(([input])=>String(input).endsWith('/groups/sync/import'))
    expect(importCall).toBeDefined()
    expect(JSON.parse(String(importCall?.[1]?.body))).toEqual({connection_id:oneBot.id,external_ids:['10001','10002'],rule_pack:'coc6'})
    await waitFor(()=>expect(fetchMock).toHaveBeenCalledTimes(2))
  })
})
