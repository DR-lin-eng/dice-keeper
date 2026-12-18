import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { CampaignsPage } from './App'
import type { Campaign, Group } from './types'

const groups:Group[]=[
  {
    id:'11111111-1111-1111-1111-111111111111',
    name:'雾港调查局',
    external_id:'10001',
    transport_kind:'one_bot11',
    rule_pack:'coc7',
    bot_enabled:true,
    recording_enabled:true,
    ai_enabled:false,
    requires_bot_mention:false,
    member_count:6,
  },
  {
    id:'22222222-2222-2222-2222-222222222222',
    name:'红湖大学跑团群',
    external_id:'10002',
    transport_kind:'one_bot11',
    rule_pack:'coc7',
    bot_enabled:true,
    recording_enabled:false,
    ai_enabled:false,
    requires_bot_mention:false,
    member_count:5,
  },
]

const campaigns:Campaign[]=[
  {
    id:'33333333-3333-3333-3333-333333333333',
    group_id:groups[0].id,
    group_name:groups[0].name,
    group_external_id:groups[0].external_id,
    name:'雾港疑云',
    rule_pack:'coc7',
    status:'active',
    secret_mode:false,
    started_at:'2026-07-30T02:00:00Z',
  },
  {
    id:'44444444-4444-4444-4444-444444444444',
    group_id:groups[1].id,
    group_name:groups[1].name,
    group_external_id:groups[1].external_id,
    name:'深夜藏书室',
    rule_pack:'coc5',
    status:'planned',
    secret_mode:true,
    started_at:'2026-07-31T02:00:00Z',
  },
]

function json(value:unknown,status=200){
  return new Response(JSON.stringify(value),{status,headers:{'content-type':'application/json'}})
}

function renderCampaigns(){
  const client=new QueryClient({defaultOptions:{queries:{retry:false},mutations:{retry:false}}})
  return render(<QueryClientProvider client={client}><CampaignsPage/></QueryClientProvider>)
}

function installListFetch(initial:Campaign[]=campaigns){
  let current=[...initial]
  const fetchMock=vi.fn(async(input:RequestInfo|URL,init?:RequestInit)=>{
    const url=String(input)
    if(url.endsWith('/campaigns')&&(init?.method??'GET')==='GET')return json(current)
    if(url.endsWith('/groups'))return json(groups)
    const deleted=current.find(campaign=>url.endsWith(`/campaigns/${campaign.id}`)&&init?.method==='DELETE')
    if(deleted){
      current=current.filter(campaign=>campaign.id!==deleted.id)
      return new Response(null,{status:204})
    }
    throw new Error(`unexpected request: ${url}`)
  })
  vi.stubGlobal('fetch',fetchMock)
  return fetchMock
}

describe('campaign list controls',()=>{
  beforeEach(()=>{document.cookie='dice_csrf=test-token; path=/'})
  afterEach(()=>{cleanup();vi.unstubAllGlobals();vi.restoreAllMocks()})

  it('searches by campaign name, group number and group name',async()=>{
    installListFetch()
    renderCampaigns()

    const search=await screen.findByLabelText('搜索跑团')

    fireEvent.change(search,{target:{value:'雾港疑云'}})
    expect(screen.getByText('雾港疑云')).toBeVisible()
    expect(screen.queryByText('深夜藏书室')).not.toBeInTheDocument()

    fireEvent.change(search,{target:{value:'10002'}})
    expect(screen.getByText('深夜藏书室')).toBeVisible()
    expect(screen.queryByText('雾港疑云')).not.toBeInTheDocument()

    fireEvent.change(search,{target:{value:'雾港调查局'}})
    expect(screen.getByText('雾港疑云')).toBeVisible()
    expect(screen.queryByText('深夜藏书室')).not.toBeInTheDocument()
  })

  it('restores every campaign after clearing the search',async()=>{
    installListFetch()
    renderCampaigns()

    const search=await screen.findByLabelText('搜索跑团')
    fireEvent.change(search,{target:{value:'10002'}})
    expect(screen.queryByText('雾港疑云')).not.toBeInTheDocument()

    fireEvent.change(search,{target:{value:''}})
    expect(screen.getByText('雾港疑云')).toBeVisible()
    expect(screen.getByText('深夜藏书室')).toBeVisible()
  })

  it('requires confirmation before sending DELETE',async()=>{
    const fetchMock=installListFetch()
    const confirm=vi.spyOn(window,'confirm').mockReturnValueOnce(false).mockReturnValueOnce(true)
    renderCampaigns()

    const remove=await screen.findByRole('button',{name:/删除.*雾港疑云/})
    fireEvent.click(remove)
    expect(confirm).toHaveBeenCalledWith(expect.stringContaining('雾港疑云'))
    expect(fetchMock.mock.calls.some(([input,init])=>String(input).endsWith(`/campaigns/${campaigns[0].id}`)&&(init?.method==='DELETE'))).toBe(false)

    fireEvent.click(remove)
    await waitFor(()=>expect(fetchMock).toHaveBeenCalledWith(
      `/api/v1/campaigns/${campaigns[0].id}`,
      expect.objectContaining({method:'DELETE'}),
    ))
  })

  it('refreshes the campaign list after a successful deletion',async()=>{
    const fetchMock=installListFetch()
    vi.spyOn(window,'confirm').mockReturnValue(true)
    renderCampaigns()

    fireEvent.click(await screen.findByRole('button',{name:/删除.*雾港疑云/}))

    await waitFor(()=>expect(screen.queryByText('雾港疑云')).not.toBeInTheDocument())
    expect(screen.getByText('深夜藏书室')).toBeVisible()
    expect(fetchMock.mock.calls.filter(([input,init])=>String(input).endsWith('/campaigns')&&(init?.method??'GET')==='GET')).toHaveLength(2)
  })
})
