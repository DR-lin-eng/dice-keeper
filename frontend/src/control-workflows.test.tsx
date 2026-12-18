import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { CharacterPane, CommandManualPage, FeedPane, GroupsPage, InviteManager, KeywordReplyManager, LibraryPage, ReplyProfileManager, ReplyTemplateManager } from './App'
import type { CampaignIdentity, Character, ChatMessage, Group, HiddenRollLog, ReplyProfile, User, ValueHistory } from './types'

const keeper:User={
  id:'11111111-1111-1111-1111-111111111111',
  username:'keeper',
  display_name:'测试 KP',
  role:'keeper',
  created_at:'2026-07-29T00:00:00Z',
}

const admin:User={...keeper,username:'admin',display_name:'站点管理员',role:'admin'}

const group:Group={
  id:'22222222-2222-2222-2222-222222222222',
  name:'雾港调查局',
  external_id:'10001',
  transport_kind:'one_bot11',
  rule_pack:'coc7',
  bot_enabled:true,
  recording_enabled:false,
  ai_enabled:false,
  requires_bot_mention:false,
  member_count:4,
}

const character:Character={
  id:'33333333-3333-3333-3333-333333333333',
  campaign_id:'44444444-4444-4444-4444-444444444444',
  owner_identity_id:'55555555-5555-5555-5555-555555555555',
  owner_display_name:'示例玩家',
  owner_external_id:'20001',
  owner_transport_kind:'one_bot11',
  owner_bot_id:'30001',
  name:'林恩',
  locked:false,
  current:false,
  values:{hp:11,san:55,dex:70,侦查:80},
  revision:3,
}

const campaignIdentities:CampaignIdentity[]=[
  {
    id:'55555555-5555-5555-5555-555555555555',
    display_name:'示例玩家',
    external_id:'20001',
    transport_kind:'one_bot11',
    bot_id:'30001',
  },
  {
    id:'77777777-7777-7777-7777-777777777777',
    display_name:'雾灯小姐',
    external_id:'open-id-player-2',
    transport_kind:'qq_official',
    bot_id:'official-bot-1',
  },
]

type FetchHandler=(input:RequestInfo|URL,init?:RequestInit)=>Promise<Response>

function characterFetch(handler?:FetchHandler){
  return vi.fn(async(input:RequestInfo|URL,init?:RequestInit)=>{
    const url=String(input)
    if(url.endsWith(`/campaigns/${character.campaign_id}/identities`)){
      return new Response(JSON.stringify(campaignIdentities),{status:200,headers:{'content-type':'application/json'}})
    }
    if(handler)return handler(input,init)
    throw new Error('unexpected request: '+url)
  })
}

function renderWithQuery(ui:React.ReactNode){
  const client=new QueryClient({defaultOptions:{queries:{retry:false},mutations:{retry:false}}})
  return render(<QueryClientProvider client={client}>{ui}</QueryClientProvider>)
}

describe('group and character controls',()=>{
  beforeEach(()=>{document.cookie='dice_csrf=test-token; path=/';vi.stubGlobal('fetch',characterFetch())})
  afterEach(()=>{cleanup();vi.unstubAllGlobals();vi.restoreAllMocks()})

  it('refreshes a newly added group while the initial list is pending',async()=>{
    let reads=0
    let finishFirst!:(result:Response)=>void
    const first=new Promise<Response>(resolve=>{finishFirst=resolve})
    vi.stubGlobal('fetch',vi.fn(async(input:RequestInfo|URL,init?:RequestInit)=>{
      if(!String(input).endsWith('/groups'))return Response.json([])
      if(init?.method==='POST')return Response.json(group)
      return ++reads===1?first:Response.json([group])
    }))
    renderWithQuery(<GroupsPage user={admin}/>)
    fireEvent.click(screen.getByRole('button',{name:'添加群'}))
    const dialog=within(screen.getByRole('dialog',{name:'添加 QQ 群'}))
    fireEvent.change(dialog.getByLabelText('群名称'),{target:{value:group.name}})
    fireEvent.change(dialog.getByLabelText('群 OpenID / 群号'),{target:{value:group.external_id}})
    fireEvent.click(dialog.getByRole('button',{name:'保存'}))
    await screen.findByText(group.name)
    finishFirst(Response.json([]))
    await waitFor(()=>expect(screen.getByText(group.name)).toBeVisible())
  })

  it('requires an explicit group and hides the old invitation after switching',async()=>{
    const second={...group,id:keeper.id,name:'灯塔',external_id:'10002'}
    const fetchMock=vi.fn(async(input:RequestInfo|URL)=>new Response(JSON.stringify(
      String(input).endsWith('/groups')?[group,second]:{invite_url:'https://dice.example.test/invite/demo'}
    )))
    vi.stubGlobal('fetch',fetchMock)
    renderWithQuery(<InviteManager/>)
    await screen.findByRole('option',{name:'灯塔 · 10002'})
    const select=screen.getByRole('combobox',{name:'授权群'})
    const generate=screen.getByRole('button',{name:'生成 7 天邀请链接'})
    expect(generate).toBeDisabled()
    fireEvent.change(select,{target:{value:second.id}})
    fireEvent.click(generate)
    await screen.findByLabelText('KP 邀请链接')
    expect(fetchMock).toHaveBeenCalledWith('/api/v1/invitations',expect.objectContaining({
      method:'POST',body:JSON.stringify({role:'keeper',group_id:second.id,expires_days:7}),
    }))
    fireEvent.change(select,{target:{value:group.id}})
    expect(screen.queryByLabelText('KP 邀请链接')).toBeNull()
  })

  it('asks before allowing the group to share context with AI',async()=>{
    const fetchMock=vi.fn(async(input:RequestInfo|URL)=>new Response(JSON.stringify(
      String(input).endsWith('/groups')?[group]:String(input).endsWith('/settings')?{...group,ai_enabled:true}:[]
    )))
    vi.stubGlobal('fetch',fetchMock)
    const confirm=vi.spyOn(window,'confirm').mockReturnValueOnce(false).mockReturnValueOnce(true)
    renderWithQuery(<GroupsPage user={admin}/>)
    const toggle=await screen.findByRole('checkbox',{name:'雾港调查局允许使用 AI'})
    const endpoint=`/api/v1/groups/${group.id}/settings`
    fireEvent.click(toggle)
    expect(confirm).toHaveBeenCalledOnce()
    expect(fetchMock).not.toHaveBeenCalledWith(endpoint,expect.anything())
    fireEvent.click(toggle)
    await waitFor(()=>expect(fetchMock).toHaveBeenCalledWith(endpoint,expect.objectContaining({
      method:'POST',body:JSON.stringify({ai_enabled:true}),
    })))
  })

  it('turns off group responses through the group settings endpoint',async()=>{
    const fetchMock=vi.fn(async(input:RequestInfo|URL,init?:RequestInit)=>{
      const url=String(input)
      if(url.endsWith(`/groups/${group.id}/settings`)){
        return new Response(JSON.stringify({...group,bot_enabled:false}),{status:200,headers:{'content-type':'application/json'}})
      }
      if(url.endsWith('/groups')){
        return new Response(JSON.stringify([group]),{status:200,headers:{'content-type':'application/json'}})
      }
      throw new Error('unexpected request: '+url)
    })
    vi.stubGlobal('fetch',fetchMock)

    renderWithQuery(<GroupsPage user={keeper}/>)
    const toggle=await screen.findByRole('checkbox',{name:'雾港调查局机器人响应'})
    expect(toggle).toBeChecked()
    fireEvent.click(toggle)

    await waitFor(()=>expect(fetchMock).toHaveBeenCalledWith(
      `/api/v1/groups/${group.id}/settings`,
      expect.objectContaining({method:'POST',body:JSON.stringify({bot_enabled:false})}),
    ))
  })

  it('enables group message recording through the group settings endpoint',async()=>{
    const fetchMock=vi.fn(async(input:RequestInfo|URL)=>{
      const url=String(input)
      if(url.endsWith(`/groups/${group.id}/settings`)){
        return new Response(JSON.stringify({...group,recording_enabled:true}),{status:200,headers:{'content-type':'application/json'}})
      }
      if(url.endsWith('/groups')){
        return new Response(JSON.stringify([group]),{status:200,headers:{'content-type':'application/json'}})
      }
      throw new Error('unexpected request: '+url)
    })
    vi.stubGlobal('fetch',fetchMock)

    renderWithQuery(<GroupsPage user={keeper}/>)
    const toggle=await screen.findByRole('checkbox',{name:'雾港调查局群消息记录'})
    expect(toggle).not.toBeChecked()
    fireEvent.click(toggle)

    await waitFor(()=>expect(fetchMock).toHaveBeenCalledWith(
      `/api/v1/groups/${group.id}/settings`,
      expect.objectContaining({method:'POST',body:JSON.stringify({recording_enabled:true})}),
    ))
  })

  it('sends a keeper-authored message through the selected group bot',async()=>{
    const activeGroup={...group,recording_enabled:true}
    const campaignId='44444444-4444-4444-4444-444444444444'
    const fetchMock=vi.fn(async(input:RequestInfo|URL)=>{
      const url=String(input)
      if(url.endsWith(`/campaigns/${campaignId}/messages`)){
        return new Response(JSON.stringify({sent:true,recorded:true,connection_name:'NapCat 主连接'}),{status:200,headers:{'content-type':'application/json'}})
      }
      throw new Error('unexpected request: '+url)
    })
    vi.stubGlobal('fetch',fetchMock)

    renderWithQuery(<FeedPane campaignId={campaignId} campaignActive group={activeGroup} messages={[]}/>)
    fireEvent.change(screen.getByLabelText('机器人发言内容'),{target:{value:'来自 KP 工作台'}})
    fireEvent.click(screen.getByTitle('发送到 QQ 群'))

    await screen.findByText('已通过 NapCat 主连接 发送并写入团聊记录')
    expect(fetchMock).toHaveBeenCalledWith(
      `/api/v1/campaigns/${campaignId}/messages`,
      expect.objectContaining({method:'POST',body:JSON.stringify({content:'来自 KP 工作台'})}),
    )
  })

  it('disables keeper-authored messages for a historical campaign',()=>{
    const fetchMock=vi.fn()
    vi.stubGlobal('fetch',fetchMock)

    renderWithQuery(<FeedPane campaignId="44444444-4444-4444-4444-444444444444" campaignActive={false} group={group} messages={[]}/>)

    expect(screen.getByLabelText('机器人发言内容')).toBeDisabled()
    expect(screen.getByTitle('发送到 QQ 群')).toBeDisabled()
    expect(screen.getByText('仅进行中的跑团可发送')).toBeVisible()
    fireEvent.submit(screen.getByLabelText('机器人发言内容').closest('form')!)
    expect(fetchMock).not.toHaveBeenCalled()
  })

  it('follows new chat messages while at the bottom and pauses while reviewing history',()=>{
    const campaignId='44444444-4444-4444-4444-444444444444'
    const message=(id:string,content:string):ChatMessage=>({
      id,campaign_id:campaignId,sender_name:'调查员',content,is_command:false,occurred_at:`2026-07-30T02:0${id}:00Z`,
    })
    const client=new QueryClient()
    const {rerender}=render(<QueryClientProvider client={client}><FeedPane campaignId={campaignId} campaignActive group={group} messages={[]}/></QueryClientProvider>)
    const list=screen.getByRole('log',{name:'团聊记录列表'})
    Object.defineProperties(list,{
      clientHeight:{configurable:true,value:200},
      scrollHeight:{configurable:true,writable:true,value:600},
      scrollTop:{configurable:true,writable:true,value:0},
    })

    rerender(<QueryClientProvider client={client}><FeedPane campaignId={campaignId} campaignActive group={group} messages={[message('1','第一条')]}/></QueryClientProvider>)
    expect(list.scrollTop).toBe(600)

    list.scrollTop=100
    fireEvent.scroll(list)
    Object.defineProperty(list,'scrollHeight',{configurable:true,value:700})
    rerender(<QueryClientProvider client={client}><FeedPane campaignId={campaignId} campaignActive group={group} messages={[message('1','第一条'),message('2','第二条')]}/></QueryClientProvider>)
    expect(list.scrollTop).toBe(100)

    list.scrollTop=500
    fireEvent.scroll(list)
    Object.defineProperty(list,'scrollHeight',{configurable:true,value:800})
    rerender(<QueryClientProvider client={client}><FeedPane campaignId={campaignId} campaignActive group={group} messages={[message('1','第一条'),message('2','第二条'),message('3','第三条')]}/></QueryClientProvider>)
    expect(list.scrollTop).toBe(800)
  })

  it('renders field-level value history from web, QQ and AI writes',()=>{
    const campaignId='44444444-4444-4444-4444-444444444444'
    const valueHistory:ValueHistory[]=[
      {
        id:'60000000-0000-0000-0000-000000000001',action:'character.updated',character_id:character.id,character_name:'林恩',
        before_value:{name:'旧名',locked:false,values:{hp:11,san:55}},after_value:{name:'林恩',locked:true,values:{hp:9,san:55}},
        occurred_at:'2026-07-30T02:00:00Z',actor:{id:keeper.id,display_name:'测试 KP'},
      },
      {
        id:'60000000-0000-0000-0000-000000000002',action:'character.san.apply',character_id:character.id,character_name:'林恩',
        before_value:{san:55},after_value:{san:50},occurred_at:'2026-07-30T02:01:00Z',actor:null,
      },
      {
        id:'60000000-0000-0000-0000-000000000003',action:'character.ai_suggestion.applied',character_id:character.id,character_name:'林恩',
        before_value:{field:'dex',old:70},after_value:{field:'dex',new:65},occurred_at:'2026-07-30T02:02:00Z',actor:{id:keeper.id,display_name:'测试 KP'},
      },
      {
        id:'60000000-0000-0000-0000-000000000004',action:'character.locked',character_id:character.id,character_name:'林恩',
        before_value:{locked:false},after_value:{locked:true},occurred_at:'2026-07-30T02:03:00Z',actor:null,
      },
    ]

    renderWithQuery(<FeedPane campaignId={campaignId} campaignActive group={group} messages={[]} valueHistory={valueHistory}/>)

    const list=screen.getByLabelText('数值轨迹列表')
    expect(within(list).getAllByRole('article')).toHaveLength(3)
    expect(within(list).getByText('生命值 (HP)')).toBeVisible()
    expect(within(list).getByText('理智 (SAN)')).toBeVisible()
    expect(within(list).getByText('敏捷')).toBeVisible()
    expect(within(list).getByText('网页 · 测试 KP')).toBeVisible()
    expect(within(list).getByText('QQ 群命令')).toBeVisible()
    expect(within(list).getByText('AI 建议 · 测试 KP')).toBeVisible()
    expect(within(list).queryByText('锁定状态')).not.toBeInTheDocument()
    expect(within(list).getAllByText('11')).toHaveLength(1)
    expect(within(list).getAllByText('9')).toHaveLength(1)
  })

  it('shows keeper-only hidden roll details in the campaign activity panel',()=>{
    const campaignId='44444444-4444-4444-4444-444444444444'
    const hiddenRolls:HiddenRollLog[]=[{
      id:'70000000-0000-0000-0000-000000000001',
      campaign_id:campaignId,
      actor_identity_id:'55555555-5555-5555-5555-555555555555',
      actor_name:'示例玩家',
      expression:'2d6+3',
      result:{
        expression:'2d6+3',
        reason:'侦查',
        value:11,
        terms:[{notation:'2d6',faces:6,results:[3,5],subtotal:8}],
      },
      visibility:'keeper_only',
      algorithm:'chacha20-v1',
      created_at:'2026-07-30T02:04:00Z',
    }]

    renderWithQuery(<FeedPane campaignId={campaignId} campaignActive group={group} messages={[]} hiddenRolls={hiddenRolls}/> )
    fireEvent.click(screen.getByRole('tab',{name:/暗骰记录/}))

    const list=screen.getByLabelText('暗骰记录列表')
    expect(within(list).getByText('示例玩家')).toBeVisible()
    expect(within(list).getByText('2d6+3 · 侦查')).toBeVisible()
    expect(within(list).getByText('11')).toBeVisible()
    expect(within(list).getByText('2d6=[3, 5]')).toBeVisible()
    expect(within(list).getByText('仅 KP · chacha20-v1')).toBeVisible()
  })

  it('shows value history loading and error states',()=>{
    const campaignId='44444444-4444-4444-4444-444444444444'
    const {rerender}=renderWithQuery(<FeedPane campaignId={campaignId} campaignActive group={group} messages={[]} valueHistoryLoading/>)
    expect(screen.getByLabelText('正在读取数值轨迹')).toBeVisible()

    rerender(<QueryClientProvider client={new QueryClient()}><FeedPane campaignId={campaignId} campaignActive group={group} messages={[]} valueHistoryError={new Error('请求失败')}/></QueryClientProvider>)
    expect(screen.getByText('数值轨迹加载失败')).toBeVisible()
  })

  it('locks a character and exposes its JSON export URL',async()=>{
    const fetchMock=characterFetch(async(input:RequestInfo|URL,init?:RequestInit)=>{
      const url=String(input)
      if(url.endsWith(`/campaigns/${character.campaign_id}/characters/${character.id}`)){
        return new Response(JSON.stringify({...character,locked:true}),{status:200,headers:{'content-type':'application/json'}})
      }
      throw new Error('unexpected request: '+url)
    })
    vi.stubGlobal('fetch',fetchMock)

    renderWithQuery(<CharacterPane campaignId={character.campaign_id} rulePack="coc7" characters={[character]}/>)
    expect(screen.getByTitle('导出角色卡 JSON')).toHaveAttribute(
      'href',
      `/api/v1/campaigns/${character.campaign_id}/characters/${character.id}/export`,
    )
    fireEvent.click(screen.getByTitle('锁定角色卡'))

    await waitFor(()=>expect(fetchMock).toHaveBeenCalledWith(
      `/api/v1/campaigns/${character.campaign_id}/characters/${character.id}`,
      expect.objectContaining({method:'POST',body:JSON.stringify({locked:true})}),
    ))
  })

  it('expands a character card to show every attribute',()=>{
    renderWithQuery(<CharacterPane campaignId={character.campaign_id} rulePack="coc7" characters={[character]}/>)

    fireEvent.click(screen.getByRole('button',{name:'展开林恩全部属性'}))
    const values=screen.getByRole('region',{name:'林恩全部属性'})
    expect(within(values).getByText('侦查')).toBeVisible()
    expect(within(values).getByText('80')).toBeVisible()

    fireEvent.click(screen.getByRole('button',{name:'收起林恩全部属性'}))
    expect(screen.queryByRole('region',{name:'林恩全部属性'})).not.toBeInTheDocument()
  })

  it('maps Chinese COC characteristics into the HP SAN and DEX summary',()=>{
    renderWithQuery(<CharacterPane campaignId={character.campaign_id} rulePack="coc7" characters={[{
      ...character,
      values:{体质:55,体型:64,意志:71,敏捷:70,侦查:80},
    }]}/>)

    expect(screen.getByText('HP').nextElementSibling).toHaveTextContent('11')
    expect(screen.getByText('SAN').nextElementSibling).toHaveTextContent('71')
    expect(screen.getByText('DEX').nextElementSibling).toHaveTextContent('70')
  })

  it('merges SAN case variants while keeping unrelated ph data independent',()=>{
    renderWithQuery(<CharacterPane campaignId={character.campaign_id} rulePack="coc7" characters={[{
      ...character,
      values:{San:70,san:68,ph:11,敏捷:70},
    }]}/>)

    expect(screen.getByText('SAN').nextElementSibling).toHaveTextContent('68')
    expect(screen.getByText('修订 3 · 3 项属性')).toBeVisible()
    fireEvent.click(screen.getByRole('button',{name:'展开林恩全部属性'}))
    const values=screen.getByRole('region',{name:'林恩全部属性'})
    expect(within(values).getByText('san')).toBeVisible()
    expect(within(values).queryByText('San')).not.toBeInTheDocument()
    expect(within(values).getByText('ph')).toBeVisible()
    expect(within(values).getByText('11')).toBeVisible()
  })

  it('edits an attribute and submits the complete values payload',async()=>{
    const fetchMock=characterFetch(async(input:RequestInfo|URL)=>{
      const url=String(input)
      if(url.endsWith(`/campaigns/${character.campaign_id}/characters/${character.id}`)){
        return new Response(JSON.stringify({...character,values:{...character.values,侦查:85}}),{status:200,headers:{'content-type':'application/json'}})
      }
      throw new Error('unexpected request: '+url)
    })
    vi.stubGlobal('fetch',fetchMock)

    renderWithQuery(<CharacterPane campaignId={character.campaign_id} rulePack="coc7" characters={[character]}/>)
    fireEvent.click(screen.getByTitle('编辑角色卡'))
    const dialog=screen.getByRole('dialog',{name:'编辑人物卡'})
    const owner=within(dialog).getByLabelText('绑定 QQ 用户')
    await within(dialog).findByRole('option',{name:'示例玩家 · QQ 20001'})
    fireEvent.change(owner,{target:{value:campaignIdentities[0].id}})
    fireEvent.change(within(dialog).getByLabelText('侦查属性值'),{target:{value:'85'}})
    fireEvent.click(within(dialog).getByRole('button',{name:'保存'}))

    await waitFor(()=>expect(fetchMock).toHaveBeenCalledWith(
      `/api/v1/campaigns/${character.campaign_id}/characters/${character.id}`,
      expect.objectContaining({
        method:'POST',
        body:JSON.stringify({name:'林恩',locked:false,values:{hp:11,san:55,dex:70,侦查:85}}),
      }),
    ))
  })

  it('rejects empty and duplicate attribute names before saving',()=>{
    const fetchMock=characterFetch()
    vi.stubGlobal('fetch',fetchMock)

    renderWithQuery(<CharacterPane campaignId={character.campaign_id} rulePack="coc7" characters={[character]}/>)
    fireEvent.click(screen.getByTitle('编辑角色卡'))
    const dialog=screen.getByRole('dialog',{name:'编辑人物卡'})
    const firstKey=within(dialog).getByLabelText('第 1 项属性名')
    const secondKey=within(dialog).getByLabelText('第 2 项属性名')

    fireEvent.change(secondKey,{target:{value:'hp'}})
    fireEvent.click(within(dialog).getByRole('button',{name:'保存'}))
    expect(within(dialog).getByRole('alert')).toHaveTextContent('属性名不能重复')
    expect(fetchMock.mock.calls.some(([input,init])=>String(input).includes('/characters/')&&init?.method==='POST')).toBe(false)

    fireEvent.change(secondKey,{target:{value:'san'}})
    fireEvent.change(firstKey,{target:{value:'   '}})
    fireEvent.click(within(dialog).getByRole('button',{name:'保存'}))
    expect(within(dialog).getByRole('alert')).toHaveTextContent('属性名不能为空')
    expect(fetchMock.mock.calls.some(([input,init])=>String(input).includes('/characters/')&&init?.method==='POST')).toBe(false)
  })

  it('selects the current QQ character without changing values',async()=>{
    const fetchMock=characterFetch(async(input:RequestInfo|URL)=>{
      const url=String(input)
      if(url.endsWith(`/campaigns/${character.campaign_id}/characters/${character.id}`)){
        return new Response(JSON.stringify({...character,current:true}),{status:200,headers:{'content-type':'application/json'}})
      }
      throw new Error('unexpected request: '+url)
    })
    vi.stubGlobal('fetch',fetchMock)

    renderWithQuery(<CharacterPane campaignId={character.campaign_id} rulePack="coc7" characters={[character]}/>)
    fireEvent.click(screen.getByTitle('设为当前角色卡'))

    await waitFor(()=>expect(fetchMock).toHaveBeenCalledWith(
      `/api/v1/campaigns/${character.campaign_id}/characters/${character.id}`,
      expect.objectContaining({method:'POST',body:JSON.stringify({select_current:true})}),
    ))
  })

  it('clears character values only after confirmation',async()=>{
    const confirm=vi.spyOn(window,'confirm').mockReturnValue(true)
    const fetchMock=characterFetch(async(input:RequestInfo|URL)=>{
      const url=String(input)
      if(url.endsWith(`/campaigns/${character.campaign_id}/characters/${character.id}`)){
        return new Response(JSON.stringify({...character,values:{}}),{status:200,headers:{'content-type':'application/json'}})
      }
      throw new Error('unexpected request: '+url)
    })
    vi.stubGlobal('fetch',fetchMock)

    renderWithQuery(<CharacterPane campaignId={character.campaign_id} rulePack="coc7" characters={[character]}/>)
    fireEvent.click(screen.getByTitle('清空角色卡属性'))

    expect(confirm).toHaveBeenCalledWith('确认清空「林恩」的全部属性？角色卡本身会保留。')
    await waitFor(()=>expect(fetchMock).toHaveBeenCalledWith(
      `/api/v1/campaigns/${character.campaign_id}/characters/${character.id}`,
      expect.objectContaining({method:'POST',body:JSON.stringify({clear_values:true})}),
    ))
  })

  it('shows the bound QQ identity on the character card',()=>{
    renderWithQuery(<CharacterPane campaignId={character.campaign_id} rulePack="coc7" characters={[character]}/>)

    expect(screen.getByText('示例玩家 · QQ 20001')).toBeVisible()
    expect(screen.getByText('示例玩家 · QQ 20001')).toHaveAttribute('title','示例玩家 · QQ 20001')
  })

  it('binds an unbound character to a selected QQ identity',async()=>{
    const unbound:Character={
      ...character,
      owner_identity_id:null,
      owner_display_name:null,
      owner_external_id:null,
      owner_transport_kind:null,
      owner_bot_id:null,
    }
    const fetchMock=characterFetch(async(input:RequestInfo|URL)=>{
      const url=String(input)
      if(url.endsWith(`/campaigns/${character.campaign_id}/characters/${character.id}`)){
        return new Response(JSON.stringify({...unbound,owner_identity_id:campaignIdentities[0].id}),{status:200,headers:{'content-type':'application/json'}})
      }
      throw new Error('unexpected request: '+url)
    })
    vi.stubGlobal('fetch',fetchMock)

    renderWithQuery(<CharacterPane campaignId={character.campaign_id} rulePack="coc7" characters={[unbound]}/>)
    fireEvent.click(screen.getByTitle('编辑角色卡'))
    const dialog=screen.getByRole('dialog',{name:'编辑人物卡'})
    const owner=within(dialog).getByLabelText('绑定 QQ 用户')
    await within(dialog).findByRole('option',{name:'示例玩家 · QQ 20001'})
    fireEvent.change(owner,{target:{value:campaignIdentities[0].id}})
    fireEvent.click(within(dialog).getByRole('button',{name:'保存'}))

    await waitFor(()=>expect(fetchMock).toHaveBeenCalledWith(
      `/api/v1/campaigns/${character.campaign_id}/characters/${character.id}`,
      expect.objectContaining({
        method:'POST',
        body:JSON.stringify({name:'林恩',locked:false,values:character.values,owner_identity_id:campaignIdentities[0].id}),
      }),
    ))
  })

  it('unbinds a character from its QQ identity',async()=>{
    const fetchMock=characterFetch(async(input:RequestInfo|URL)=>{
      const url=String(input)
      if(url.endsWith(`/campaigns/${character.campaign_id}/characters/${character.id}`)){
        return new Response(JSON.stringify({...character,owner_identity_id:null}),{status:200,headers:{'content-type':'application/json'}})
      }
      throw new Error('unexpected request: '+url)
    })
    vi.stubGlobal('fetch',fetchMock)

    renderWithQuery(<CharacterPane campaignId={character.campaign_id} rulePack="coc7" characters={[character]}/>)
    fireEvent.click(screen.getByTitle('编辑角色卡'))
    const dialog=screen.getByRole('dialog',{name:'编辑人物卡'})
    await within(dialog).findByRole('option',{name:'示例玩家 · QQ 20001'})
    fireEvent.change(within(dialog).getByLabelText('绑定 QQ 用户'),{target:{value:''}})
    fireEvent.click(within(dialog).getByRole('button',{name:'保存'}))

    await waitFor(()=>expect(fetchMock).toHaveBeenCalledWith(
      `/api/v1/campaigns/${character.campaign_id}/characters/${character.id}`,
      expect.objectContaining({
        method:'POST',
        body:JSON.stringify({name:'林恩',locked:false,values:character.values,clear_owner_identity:true}),
      }),
    ))
  })

  it('draws a deck entry from the library',async()=>{
    const deckId='66666666-6666-6666-6666-666666666666'
    const fetchMock=vi.fn(async(input:RequestInfo|URL,init?:RequestInit)=>{
      const url=String(input)
      if(url.endsWith('/resources/decks')){
        return new Response(JSON.stringify([{id:deckId,name:'遭遇表',entries:['浓雾','脚步声'],draw_mode:'with_replacement'}]),{status:200,headers:{'content-type':'application/json'}})
      }
      if(url.endsWith(`/decks/${deckId}/draw`)){
        return new Response(JSON.stringify({deck_name:'遭遇表',entry:'浓雾',draw_mode:'with_replacement',remaining_count:null,reshuffled:false}),{status:200,headers:{'content-type':'application/json'}})
      }
      throw new Error('unexpected request: '+url)
    })
    vi.stubGlobal('fetch',fetchMock)

    renderWithQuery(<LibraryPage user={keeper}/>)
    expect(screen.queryByRole('button',{name:'检定文案集'})).not.toBeInTheDocument()
    expect(screen.queryByTitle('导入资料库')).not.toBeInTheDocument()
    expect(screen.queryByTitle('导出资料库')).not.toBeInTheDocument()
    fireEvent.click(await screen.findByRole('button',{name:'牌堆'}))
    fireEvent.click(await screen.findByTitle('从遭遇表抽取'))

    await screen.findByText('「遭遇表」：浓雾')
    expect(fetchMock).toHaveBeenCalledWith(
      `/api/v1/decks/${deckId}/draw`,
      expect.objectContaining({method:'POST',body:'{}'}),
    )
  })

  it('previews and imports a shared library package with the selected conflict mode',async()=>{
    const packageValue={
      kind:'dice_keeper_library',schema_version:1,exported_at:'2026-07-31T12:30:00Z',
      resources:{knowledge:[{title:'追逐',aliases:[],body_markdown:'规则',source_label:'自建'}],decks:[{name:'征兆',draw_mode:'with_replacement',entries:[{title:'钟声',body:'远处传来钟声',image_key:'asset-1'}]}],reply_templates:[
        {event_kind:'coc_check',success_level:'impale',template_text:'旧版贯穿文案',enabled:true,position:0},
        {event_kind:'san_check',success_level:'critical',template_text:'SanCheck 大成功',enabled:true,position:0},
        {event_kind:'san_check',success_level:'fumble',template_text:'SanCheck 大失败',enabled:true,position:0},
        {event_kind:'growth_check',success_level:'success',template_text:'成长成功',enabled:true,position:0},
        {event_kind:'character_rename',success_level:'renamed',template_text:'改名成功',image_key:'asset-2',enabled:true,position:0},
      ],announcements:[]},
      media:[
        {key:'asset-1',purpose:'deck_entry',content_type:'image/png',original_name:'bell.png',sha256:'abc',data_base64:'aQ=='},
        {key:'asset-2',purpose:'reply_template',content_type:'image/png',original_name:'rename.png',sha256:'def',data_base64:'aQ=='},
      ],
    }
    const normalizedPackage={...packageValue,resources:{...packageValue.resources,reply_templates:packageValue.resources.reply_templates.map(template=>template.event_kind==='coc_check'&&template.success_level==='impale'?{...template,success_level:'extreme'}:template),keyword_replies:[]}}
    let knowledgeReads=0
    const fetchMock=vi.fn(async(input:RequestInfo|URL,init?:RequestInit)=>{
      const url=String(input)
      if(url.endsWith('/library/import')&&init?.method==='POST')return new Response(JSON.stringify({knowledge:{imported:1,skipped:0},decks:{imported:1,skipped:0},deck_entries:{imported:1,skipped:0},reply_templates:{imported:5,skipped:0},keyword_replies:{imported:0,skipped:0},keyword_reply_candidates:{imported:0,skipped:0},announcements:{imported:0,skipped:0},media:{imported:2,reused:0}}),{status:200,headers:{'content-type':'application/json'}})
      if(url.endsWith('/resources/knowledge')){knowledgeReads++;return new Response('[]',{status:200,headers:{'content-type':'application/json'}})}
      throw new Error('unexpected request: '+url)
    })
    vi.stubGlobal('fetch',fetchMock)

    renderWithQuery(<LibraryPage user={admin}/>)
    fireEvent.click(screen.getByTitle('导入资料库'))
    fireEvent.change(screen.getByLabelText('夜骰资料库分享文件'),{target:{files:[new File([JSON.stringify(packageValue)],'friends-library.json',{type:'application/json'})]}})

    expect(await screen.findByText('格式版本 1', {exact:false})).toBeVisible()
    expect(screen.getByText('规则词条 1')).toBeVisible()
    expect(screen.getByText('牌堆条目 1')).toBeVisible()
    expect(screen.getByText('检定文案 5')).toBeVisible()
    expect(screen.getByText('关键词集合 0')).toBeVisible()
    expect(screen.getByText('候选回复 0')).toBeVisible()
    const slots=screen.getByLabelText('导入检定文案档位')
    expect(within(slots).getByText('常规检定 · 极难成功')).toBeVisible()
    expect(within(slots).getByText('SanCheck · 大成功')).toBeVisible()
    expect(within(slots).getByText('SanCheck · 大失败')).toBeVisible()
    expect(within(slots).getByText('成长鉴定 · 成功')).toBeVisible()
    expect(within(slots).getByText('修改名字 · 改名成功')).toBeVisible()
    expect(screen.getByText('图片 2')).toBeVisible()
    fireEvent.change(screen.getByLabelText('重复内容'),{target:{value:'copy'}})
    fireEvent.click(screen.getByRole('button',{name:'确认导入'}))

    await screen.findByText('导入完成')
    expect(screen.getByText('规则词条：导入 1')).toBeVisible()
    expect(screen.getByText('关键词集合：导入 0')).toBeVisible()
    expect(screen.getByText('候选回复：导入 0')).toBeVisible()
    await waitFor(()=>expect(knowledgeReads).toBeGreaterThanOrEqual(2))
    expect(fetchMock).toHaveBeenCalledWith('/api/v1/library/import',expect.objectContaining({method:'POST',body:JSON.stringify({package:normalizedPackage,conflict_mode:'copy'})}))
  })

  it('rejects unsupported shared library versions before upload',async()=>{
    const fetchMock=vi.fn(async(input:RequestInfo|URL)=>{
      if(String(input).endsWith('/resources/knowledge'))return new Response('[]',{status:200,headers:{'content-type':'application/json'}})
      throw new Error('unexpected request: '+String(input))
    })
    vi.stubGlobal('fetch',fetchMock)

    renderWithQuery(<LibraryPage user={admin}/>)
    fireEvent.click(screen.getByTitle('导入资料库'))
    fireEvent.change(screen.getByLabelText('夜骰资料库分享文件'),{target:{files:[new File([JSON.stringify({kind:'dice_keeper_library',schema_version:9})],'future.json',{type:'application/json'})]}})

    expect(await screen.findByRole('alert')).toHaveTextContent('暂不支持资料库分享文件版本 9')
    expect(screen.getByRole('button',{name:'确认导入'})).toBeDisabled()
    expect(fetchMock.mock.calls.some(([input])=>String(input).endsWith('/library/import'))).toBe(false)
  })

  it('rejects a shared library package with an invalid export time',async()=>{
    const fetchMock=vi.fn(async(input:RequestInfo|URL)=>{
      if(String(input).endsWith('/resources/knowledge'))return new Response('[]',{status:200,headers:{'content-type':'application/json'}})
      throw new Error('unexpected request: '+String(input))
    })
    vi.stubGlobal('fetch',fetchMock)
    const packageValue={kind:'dice_keeper_library',schema_version:1,exported_at:'not-a-date',resources:{knowledge:[],decks:[],reply_templates:[],announcements:[]},media:[]}

    renderWithQuery(<LibraryPage user={admin}/>)
    fireEvent.click(screen.getByTitle('导入资料库'))
    fireEvent.change(screen.getByLabelText('夜骰资料库分享文件'),{target:{files:[new File([JSON.stringify(packageValue)],'broken-date.json',{type:'application/json'})]}})

    expect(await screen.findByRole('alert')).toHaveTextContent('分享文件的导出时间无效')
    expect(screen.getByRole('button',{name:'确认导入'})).toBeDisabled()
    expect(fetchMock.mock.calls.some(([input])=>String(input).endsWith('/library/import'))).toBe(false)
  })

  it('creates an empty deck before adding entries',async()=>{
    const fetchMock=vi.fn(async(input:RequestInfo|URL,init?:RequestInit)=>{
      const url=String(input)
      if(url.endsWith('/resources/knowledge'))return new Response('[]',{status:200,headers:{'content-type':'application/json'}})
      if(url.endsWith('/resources/decks')&&init?.method==='POST')return new Response(JSON.stringify({id:'77777777-7777-7777-7777-777777777777',name:'调查线索',entries:[],draw_mode:'without_replacement'}),{status:200,headers:{'content-type':'application/json'}})
      if(url.endsWith('/resources/decks'))return new Response('[]',{status:200,headers:{'content-type':'application/json'}})
      throw new Error('unexpected request: '+url)
    })
    vi.stubGlobal('fetch',fetchMock)

    renderWithQuery(<LibraryPage user={admin}/>)
    fireEvent.click(await screen.findByRole('button',{name:'牌堆'}))
    fireEvent.click(screen.getByRole('button',{name:'创建牌堆'}))
    fireEvent.change(screen.getByLabelText('牌堆名称'),{target:{value:'调查线索'}})
    fireEvent.change(screen.getByLabelText('抽取模式'),{target:{value:'without_replacement'}})
    fireEvent.click(screen.getByRole('button',{name:'创建'}))

    await waitFor(()=>expect(fetchMock).toHaveBeenCalledWith(
      '/api/v1/resources/decks',
      expect.objectContaining({method:'POST',body:JSON.stringify({name:'调查线索',draw_mode:'without_replacement'})}),
    ))
  })

  it('manages exact keyword pools and uploads an image for a new candidate',async()=>{
    const setId='77777777-7777-7777-7777-777777777777'
    const assetId='88888888-8888-8888-8888-888888888888'
    const keywordSet={
      id:setId,
      keyword:'雾灯小姐',
      enabled:true,
      candidates:[
        {id:'99999999-9999-9999-9999-999999999999',keyword_reply_id:setId,content:'我在',image_asset_id:null,enabled:true,position:0},
        {id:'aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa',keyword_reply_id:setId,content:'请说',image_asset_id:assetId,enabled:false,position:1},
        {id:'bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb',keyword_reply_id:setId,content:'候选三',image_asset_id:null,enabled:true,position:2},
        {id:'cccccccc-cccc-cccc-cccc-cccccccccccc',keyword_reply_id:setId,content:'候选四',image_asset_id:null,enabled:true,position:3},
        {id:'dddddddd-dddd-dddd-dddd-dddddddddddd',keyword_reply_id:setId,content:'候选五',image_asset_id:null,enabled:true,position:4},
        {id:'eeeeeeee-eeee-eeee-eeee-eeeeeeeeeeee',keyword_reply_id:setId,content:'候选六',image_asset_id:null,enabled:true,position:5},
      ],
    }
    const mediaBodies:unknown[]=[]
    const candidateBodies:unknown[]=[]
    const createObjectURL=vi.fn().mockReturnValue('blob:keyword-preview')
    const revokeObjectURL=vi.fn()
    const TestURL=class extends URL {}
    Object.assign(TestURL,{createObjectURL,revokeObjectURL})
    vi.stubGlobal('URL',TestURL)
    const fetchMock=vi.fn(async(input:RequestInfo|URL,init?:RequestInit)=>{
      const url=String(input)
      if(url.endsWith('/media/assets')&&init?.method==='POST'){
        mediaBodies.push(JSON.parse(String(init.body)))
        return new Response(JSON.stringify({id:assetId}),{status:200,headers:{'content-type':'application/json'}})
      }
      if(url.endsWith(`/keyword-replies/${setId}/candidates`)&&init?.method==='POST'){
        candidateBodies.push(JSON.parse(String(init.body)))
        return new Response(JSON.stringify(keywordSet),{status:200,headers:{'content-type':'application/json'}})
      }
      if(url.endsWith('/keyword-replies'))return new Response(JSON.stringify([keywordSet]),{status:200,headers:{'content-type':'application/json'}})
      throw new Error('unexpected request: '+url)
    })
    vi.stubGlobal('fetch',fetchMock)

    renderWithQuery(<KeywordReplyManager/>)
    expect(await screen.findByText('6 条候选 · 5 条启用')).toBeVisible()
    expect(screen.queryByText('我在')).not.toBeInTheDocument()
    expect(screen.queryByText('请说')).not.toBeInTheDocument()
    fireEvent.click(screen.getByRole('button',{name:'展开关键词「雾灯小姐」候选'}))
    expect(screen.getByText('我在')).toBeVisible()
    expect(screen.getByText('请说')).toBeVisible()
    expect(screen.getByText('我在').closest('article')).not.toHaveClass('has-image')
    expect(screen.getByText('请说').closest('article')).toHaveClass('has-image')
    expect(screen.queryByText('候选六')).not.toBeInTheDocument()
    fireEvent.click(screen.getByRole('button',{name:'下一页'}))
    expect(screen.getByText('候选六')).toBeVisible()
    expect(screen.getByText('雾灯小姐',{selector:'code'})).toBeVisible()
    expect(screen.getByText('雾灯小姐23134',{selector:'code'})).toBeVisible()

    fireEvent.click(screen.getByRole('button',{name:'添加回复'}))
    const dialog=await screen.findByRole('dialog',{name:'添加关键词回复'})
    fireEvent.change(within(dialog).getByLabelText('回复内容'),{target:{value:'我在，正在听。'}})
    fireEvent.change(within(dialog).getByLabelText('排序'),{target:{value:'2'}})
    const image=new File([new Uint8Array([137,80,78,71])],'reply.png',{type:'image/png'})
    fireEvent.change(within(dialog).getByLabelText('图片（可选）'),{target:{files:[image]}})
    expect(await within(dialog).findByAltText('关键词回复图片预览')).toBeVisible()
    fireEvent.click(within(dialog).getByRole('button',{name:'保存回复'}))

    await waitFor(()=>{
      const error=dialog.querySelector('.form-error')?.textContent
      if(error)throw new Error(error)
      expect(mediaBodies).toHaveLength(1)
    })
    expect(mediaBodies[0]).toMatchObject({purpose:'keyword_reply',filename:'reply.png',content_type:'image/png',data_base64:'iVBORw=='})
    await waitFor(()=>expect(candidateBodies).toHaveLength(1))
    expect(candidateBodies[0]).toEqual({content:'我在，正在听。',image_asset_id:assetId,clear_image:false,enabled:true,position:2})
    expect(fetchMock).toHaveBeenCalledWith(`/api/v1/keyword-replies/${setId}/candidates`,expect.objectContaining({method:'POST'}))
  })

  it('paginates keyword sets while keeping every set collapsed initially',async()=>{
    const keywordSets=Array.from({length:11},(_,index)=>({
      id:`${index + 1}`,
      keyword:`关键词${index + 1}`,
      enabled:true,
      candidates:[],
    }))
    vi.stubGlobal('fetch',vi.fn(async(input:RequestInfo|URL)=>{
      const url=String(input)
      if(url.endsWith('/keyword-replies'))return new Response(JSON.stringify(keywordSets),{status:200,headers:{'content-type':'application/json'}})
      throw new Error('unexpected request: '+url)
    }))

    renderWithQuery(<KeywordReplyManager/>)
    expect(await screen.findByText('关键词1',{exact:true})).toBeVisible()
    expect(screen.getByText('关键词10',{exact:true})).toBeVisible()
    expect(screen.queryByText('关键词11',{exact:true})).not.toBeInTheDocument()
    expect(screen.queryByText('还没有回复候选，此关键词暂时不会触发回复')).not.toBeInTheDocument()

    fireEvent.click(screen.getByRole('button',{name:'下一页'}))
    expect(screen.getByText('关键词11',{exact:true})).toBeVisible()
    expect(screen.queryByText('关键词1',{exact:true})).not.toBeInTheDocument()
  })

  it('hosts reply template management in the administrator library',async()=>{
    const defaultTemplate={id:'abababab-abab-abab-abab-abababababab',event_kind:'coc_check',success_level:'hard',template_text:'{name}进行的{skill}鉴定结果:{expression}={roll}/{target} 【{level}】默认示例',image_asset_id:null,enabled:true,position:0,is_default:true,updated_at:'2026-07-31T00:00:00Z'}
    const fetchMock=vi.fn(async(input:RequestInfo|URL)=>{
      const url=String(input)
      if(url.endsWith('/resources/knowledge'))return new Response('[]',{status:200,headers:{'content-type':'application/json'}})
      if(url.endsWith('/reply-templates'))return new Response(JSON.stringify({events:[{id:'coc_check',label:'常规检定',description:'技能检定',variables:['name','skill','expression','roll','target','level'],levels:[{id:'hard',label:'困难成功'}]}],templates:[defaultTemplate]}),{status:200,headers:{'content-type':'application/json'}})
      throw new Error('unexpected request: '+url)
    })
    vi.stubGlobal('fetch',fetchMock)

    renderWithQuery(<LibraryPage user={admin}/>)
    fireEvent.click(await screen.findByRole('button',{name:'检定文案集'}))

    expect(await screen.findByRole('heading',{name:'检定文案集'})).toBeVisible()
    expect(await screen.findByText('困难成功',{exact:true})).toBeVisible()
    expect(screen.queryByRole('button',{name:'新增内容'})).not.toBeInTheDocument()
    expect(fetchMock.mock.calls.some(([input])=>String(input).endsWith('/resources/reply_templates'))).toBe(false)
  })

  it('creates and edits independent reply identity profiles',async()=>{
    const defaultProfile:ReplyProfile={id:'11111111-1111-1111-1111-111111111111',name:'默认身份',description:'默认',enabled:true,is_default:true,template_count:12,keyword_count:1}
    const fetchMock=vi.fn(async(input:RequestInfo|URL,init?:RequestInit)=>{
      const url=String(input)
      if(url.endsWith('/reply-profiles')&&init?.method==='POST'){
        const body=JSON.parse(String(init.body))
        return new Response(JSON.stringify({...defaultProfile,id:'22222222-2222-2222-2222-222222222222',...body,is_default:false}),{status:200,headers:{'content-type':'application/json'}})
      }
      if(url.endsWith('/reply-profiles'))return new Response(JSON.stringify([defaultProfile]),{status:200,headers:{'content-type':'application/json'}})
      throw new Error('unexpected request: '+url)
    })
    vi.stubGlobal('fetch',fetchMock)

    renderWithQuery(<ReplyProfileManager/>)
    expect(await screen.findByText('默认身份',{exact:true})).toBeVisible()
    fireEvent.click(screen.getByRole('button',{name:'新建模板'}))
    const dialog=screen.getByRole('dialog',{name:'新建身份模板'})
    fireEvent.change(within(dialog).getByLabelText('模板名称'),{target:{value:'雾灯小姐'}})
    fireEvent.change(within(dialog).getByLabelText('模板说明'),{target:{value:'温和而简洁'}})
    fireEvent.click(within(dialog).getByRole('button',{name:'创建并复制文案'}))
    await waitFor(()=>expect(fetchMock).toHaveBeenCalledWith(
      '/api/v1/reply-profiles',
      expect.objectContaining({method:'POST',body:JSON.stringify({name:'雾灯小姐',description:'温和而简洁',clone_from_id:null})}),
    ))
  })

  it('shows every new wording pool and creates an illustrated rename reply',async()=>{
    const imageId='eeeeeeee-eeee-eeee-eeee-eeeeeeeeeeee'
    const renameTemplate={id:'ffffffff-ffff-ffff-ffff-ffffffffffff',event_kind:'character_rename',success_level:'renamed',template_text:'{display_name}将角色卡「{old_name}」改名为「{new_name}」。',image_asset_id:null,enabled:true,position:0,is_default:true,updated_at:'2026-08-04T00:00:00Z'}
    const events=[
      {id:'san_check',label:'SanCheck',description:'理智检定',variables:['name','roll','target','level'],levels:[{id:'critical',label:'大成功'},{id:'success',label:'成功'},{id:'failure',label:'失败'},{id:'fumble',label:'大失败'}]},
      {id:'growth_check',label:'成长鉴定',description:'.en 成长检定',variables:['name','skill','expression','roll','target','level','increase','old_value','new_value','rule_pack'],levels:[{id:'success',label:'成长成功'},{id:'failure',label:'未成长'}]},
      {id:'character_rename',label:'修改名字',description:'.nn 与 .st rename',variables:['name','old_name','new_name','display_name'],levels:[{id:'renamed',label:'改名成功'}]},
    ]
    const createObjectURL=vi.fn().mockReturnValue('blob:rename-reply')
    const revokeObjectURL=vi.fn()
    const TestURL=class extends URL {}
    Object.assign(TestURL,{createObjectURL,revokeObjectURL})
    vi.stubGlobal('URL',TestURL)
    const fetchMock=vi.fn(async(input:RequestInfo|URL,init?:RequestInit)=>{
      const url=String(input)
      if(url.endsWith('/media/assets')&&init?.method==='POST')return new Response(JSON.stringify({id:imageId}),{status:200,headers:{'content-type':'application/json'}})
      if(url.endsWith('/reply-templates')&&init?.method==='POST')return new Response(JSON.stringify({id:'12121212-1212-1212-1212-121212121212'}),{status:200,headers:{'content-type':'application/json'}})
      if(url.endsWith('/reply-templates'))return new Response(JSON.stringify({events,templates:[renameTemplate]}),{status:200,headers:{'content-type':'application/json'}})
      throw new Error('unexpected request: '+url)
    })
    vi.stubGlobal('fetch',fetchMock)

    renderWithQuery(<ReplyTemplateManager/>)
    fireEvent.click(await screen.findByRole('tab',{name:'SanCheck'}))
    expect(screen.getByText('大成功',{exact:true})).toBeVisible()
    expect(screen.getByText('大失败',{exact:true})).toBeVisible()
    fireEvent.click(screen.getByRole('tab',{name:'成长鉴定'}))
    expect(screen.getByText('成长成功',{exact:true})).toBeVisible()
    expect(screen.getByText('未成长',{exact:true})).toBeVisible()
    fireEvent.click(screen.getByRole('tab',{name:'修改名字'}))
    fireEvent.click(screen.getByRole('button',{name:'展开改名成功文案'}))
    expect(screen.getByText('示例玩家将角色卡「旧角色名」改名为「雾灯小姐」。')).toBeVisible()
    fireEvent.click(screen.getByRole('button',{name:'添加'}))

    const dialog=await screen.findByRole('dialog',{name:'添加改名成功文案'})
    const variables=within(dialog).getByLabelText('模板变量')
    for(const variable of ['{name}','{old_name}','{new_name}','{display_name}']){
      expect(within(variables).getByRole('option',{name:variable})).toBeInTheDocument()
    }
    const image=new File([new Uint8Array([1,2,3])],'rename.png',{type:'image/png'})
    fireEvent.change(within(dialog).getByLabelText('图片'),{target:{files:[image]}})
    expect(await within(dialog).findByAltText('回复图片预览')).toHaveAttribute('src','blob:rename-reply')
    fireEvent.click(within(dialog).getByRole('button',{name:'保存文案'}))

    await waitFor(()=>expect(fetchMock).toHaveBeenCalledWith(
      '/api/v1/media/assets',
      expect.objectContaining({method:'POST',body:JSON.stringify({purpose:'reply_template',filename:'rename.png',content_type:'image/png',data_base64:'AQID'})}),
    ))
    await waitFor(()=>expect(fetchMock).toHaveBeenCalledWith(
      '/api/v1/reply-templates',
      expect.objectContaining({method:'POST',body:JSON.stringify({template_text:renameTemplate.template_text,image_asset_id:imageId,enabled:true,event_kind:'character_rename',success_level:'renamed',position:0})}),
    ))
  })

  it('saves the requested COC check reply wording',async()=>{
    const template={id:'88888888-8888-8888-8888-888888888888',event_kind:'coc_check',success_level:'hard',template_text:'{name}：{roll}/{target} {level}',image_asset_id:null,enabled:true,position:0,is_default:false,updated_at:'2026-07-31T00:00:00Z'}
    const fetchMock=vi.fn(async(input:RequestInfo|URL,init?:RequestInit)=>{
      const url=String(input)
      if(url.endsWith(`/reply-templates/${template.id}`))return new Response(JSON.stringify({...template,template_text:JSON.parse(String(init?.body)).template_text}),{status:200,headers:{'content-type':'application/json'}})
      if(url.endsWith('/reply-templates'))return new Response(JSON.stringify({events:[{id:'coc_check',label:'常规检定',description:'技能检定',variables:['name','skill','expression','roll','target','level','dice','rule_pack'],levels:[{id:'hard',label:'困难成功'}]}],templates:[template]}),{status:200,headers:{'content-type':'application/json'}})
      throw new Error('unexpected request: '+url)
    })
    vi.stubGlobal('fetch',fetchMock)
    const wording='示例玩家进行的侦查鉴定结果:1d100=39/80 【困难成功】这不是还挺能干的吗？我有改观。'

    renderWithQuery(<ReplyTemplateManager/>)
    fireEvent.click(await screen.findByRole('button',{name:'展开困难成功文案'}))
    fireEvent.click(await screen.findByRole('button',{name:/示例玩家：39\/80/}))
    fireEvent.change(screen.getByLabelText('回复文案'),{target:{value:wording}})
    fireEvent.click(screen.getByRole('button',{name:'保存文案'}))

    await waitFor(()=>expect(fetchMock).toHaveBeenCalledWith(
      `/api/v1/reply-templates/${template.id}`,
      expect.objectContaining({method:'POST',body:JSON.stringify({template_text:wording,image_asset_id:null,enabled:true,clear_image:false})}),
    ))
  })

  it('adds a SanCheck failure candidate to the random wording pool',async()=>{
    const fetchMock=vi.fn(async(input:RequestInfo|URL,init?:RequestInit)=>{
      const url=String(input)
      if(url.endsWith('/reply-templates')&&init?.method==='POST')return new Response(JSON.stringify({id:'99999999-9999-9999-9999-999999999999'}),{status:200,headers:{'content-type':'application/json'}})
      if(url.endsWith('/reply-templates'))return new Response(JSON.stringify({events:[{id:'san_check',label:'SanCheck',description:'理智检定',variables:['name','roll','target','level','loss','san_before','san_after'],levels:[{id:'failure',label:'失败'}]}],templates:[]}),{status:200,headers:{'content-type':'application/json'}})
      throw new Error('unexpected request: '+url)
    })
    vi.stubGlobal('fetch',fetchMock)
    const wording='{name}的SanCheck: {roll}/{target} 【{level}】你看上去气色不太好。'

    renderWithQuery(<ReplyTemplateManager/>)
    fireEvent.click(await screen.findByRole('button',{name:'添加'}))
    fireEvent.change(screen.getByLabelText('回复文案'),{target:{value:wording}})
    expect(screen.getByText('san=65-5=60')).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button',{name:'保存文案'}))

    await waitFor(()=>expect(fetchMock).toHaveBeenCalledWith(
      '/api/v1/reply-templates',
      expect.objectContaining({method:'POST',body:JSON.stringify({template_text:wording,image_asset_id:null,enabled:true,event_kind:'san_check',success_level:'failure',position:0})}),
    ))
  })

  it('marks default wording as a reference and creates a custom copy',async()=>{
    const defaultTemplate={id:'aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa',event_kind:'coc_check',success_level:'critical',template_text:'{name}进行的{skill}鉴定结果:{expression}={roll}/{target} 【{level}】默认示例',image_asset_id:null,enabled:true,position:0,is_default:true,updated_at:'2026-07-31T00:00:00Z'}
    const fetchMock=vi.fn(async(input:RequestInfo|URL,init?:RequestInit)=>{
      const url=String(input)
      if(url.endsWith('/reply-templates')&&init?.method==='POST'){
        const body=JSON.parse(String(init.body))
        return new Response(JSON.stringify({...defaultTemplate,id:'bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb',...body,is_default:false}),{status:200,headers:{'content-type':'application/json'}})
      }
      if(url.endsWith('/reply-templates'))return new Response(JSON.stringify({events:[{id:'coc_check',label:'常规检定',description:'技能检定',variables:['name','skill','expression','roll','target','level','dice','rule_pack'],levels:[{id:'critical',label:'大成功'}]}],templates:[defaultTemplate]}),{status:200,headers:{'content-type':'application/json'}})
      throw new Error('unexpected request: '+url)
    })
    vi.stubGlobal('fetch',fetchMock)

    renderWithQuery(<ReplyTemplateManager/>)
    const pool=await screen.findByText('大成功',{exact:true})
    const level=pool.closest<HTMLElement>('.reply-pool-level')!
    expect(within(level).queryByText('默认示例',{exact:true})).not.toBeInTheDocument()
    fireEvent.click(within(level).getByRole('button',{name:'展开大成功文案'}))
    expect(within(level).getByText('默认示例',{exact:true})).toBeVisible()
    expect(within(level).getByRole('button',{name:/1d100=5\/80 【大成功】默认示例/})).toBeVisible()
    expect(within(level).queryByTitle('删除文案')).toBeNull()
    fireEvent.click(within(level).getByRole('button',{name:'收起大成功文案'}))
    expect(within(level).queryByText('默认示例',{exact:true})).not.toBeInTheDocument()
    fireEvent.click(within(level).getByRole('button',{name:'展开大成功文案'}))
    fireEvent.click(within(level).getByRole('button',{name:'以此为参考新增'}))

    const dialog=await screen.findByRole('dialog',{name:'以此为参考新增大成功文案'})
    expect(within(dialog).getByLabelText('回复文案')).toHaveValue(defaultTemplate.template_text)
    fireEvent.click(within(dialog).getByRole('button',{name:'保存文案'}))
    await waitFor(()=>expect(fetchMock).toHaveBeenCalledWith(
      '/api/v1/reply-templates',
      expect.objectContaining({method:'POST',body:JSON.stringify({template_text:defaultTemplate.template_text,image_asset_id:null,enabled:true,event_kind:'coc_check',success_level:'critical',position:0})}),
    ))
  })

  it('previews temporary insanity with the actual intelligence check result',async()=>{
    const templates=[
      {id:'cccccccc-cccc-cccc-cccc-cccccccccccc',event_kind:'temporary_insanity',success_level:'triggered',template_text:'智力鉴定 {expression}={roll}/{target} 【{level}】触发',image_asset_id:null,enabled:true,position:0,is_default:true,updated_at:'2026-07-31T00:00:00Z'},
      {id:'dddddddd-dddd-dddd-dddd-dddddddddddd',event_kind:'temporary_insanity',success_level:'avoided',template_text:'智力鉴定 {expression}={roll}/{target} 【{level}】避免',image_asset_id:null,enabled:true,position:0,is_default:true,updated_at:'2026-07-31T00:00:00Z'},
    ]
    vi.stubGlobal('fetch',vi.fn(async(input:RequestInfo|URL)=>{
      const url=String(input)
      if(url.endsWith('/reply-templates'))return new Response(JSON.stringify({events:[{id:'temporary_insanity',label:'临时疯狂',description:'智力检定',variables:['name','expression','roll','target','level'],levels:[{id:'triggered',label:'陷入临时疯狂'},{id:'avoided',label:'未陷入临时疯狂'}]}],templates}),{status:200,headers:{'content-type':'application/json'}})
      throw new Error('unexpected request: '+url)
    }))

    renderWithQuery(<ReplyTemplateManager/>)
    fireEvent.click(await screen.findByRole('button',{name:'展开陷入临时疯狂文案'}))
    fireEvent.click(screen.getByRole('button',{name:'展开未陷入临时疯狂文案'}))
    expect(await screen.findByText('智力鉴定 1d100=40/65 【成功】触发')).toBeVisible()
    expect(screen.getByText('智力鉴定 1d100=70/65 【失败】避免')).toBeVisible()
  })

  it('previews insanity symptom pools and resets collapsed levels when switching events',async()=>{
    const events=[
      {id:'insanity_realtime',label:'即时疯狂',description:'.ti',variables:['name','symptom_roll','symptom_title','symptom_description','duration','duration_unit','secondary_detail'],levels:[{id:'symptom_9',label:'症状 9（恐惧症子表）'}]},
      {id:'insanity_summary',label:'总结疯狂',description:'.li',variables:['name','symptom_roll','symptom_title','symptom_english_title','symptom_description','duration','duration_unit','secondary_detail'],levels:[{id:'symptom_9',label:'症状 9（恐惧症子表）'}]},
      {id:'permanent_insanity',label:'永久疯狂',description:'.pi',variables:['name'],levels:[{id:'permanent',label:'永久疯狂'}]},
    ]
    const templates=[
      {id:'11111111-1111-1111-1111-111111111111',event_kind:'insanity_realtime',success_level:'symptom_9',template_text:'{name}即时：{symptom_title}{secondary_detail}，持续{duration}{duration_unit}',image_asset_id:null,enabled:true,position:0,is_default:true,updated_at:'2026-08-05T00:00:00Z'},
      {id:'22222222-2222-2222-2222-222222222222',event_kind:'insanity_summary',success_level:'symptom_9',template_text:'{name}总结：{symptom_title}（{symptom_english_title}）{secondary_detail}，持续{duration}{duration_unit}',image_asset_id:null,enabled:true,position:0,is_default:true,updated_at:'2026-08-05T00:00:00Z'},
      {id:'33333333-3333-3333-3333-333333333333',event_kind:'permanent_insanity',success_level:'permanent',template_text:'{name}进入永久性疯狂。',image_asset_id:null,enabled:true,position:0,is_default:true,updated_at:'2026-08-05T00:00:00Z'},
    ]
    vi.stubGlobal('fetch',vi.fn(async(input:RequestInfo|URL)=>{
      if(String(input).endsWith('/reply-templates'))return new Response(JSON.stringify({events,templates}),{status:200,headers:{'content-type':'application/json'}})
      throw new Error('unexpected request: '+String(input))
    }))

    renderWithQuery(<ReplyTemplateManager/>)
    expect(await screen.findByText('症状 9（恐惧症子表）',{exact:true})).toBeVisible()
    expect(screen.queryByText(/示例玩家即时：恐惧/)).not.toBeInTheDocument()
    fireEvent.click(screen.getByRole('button',{name:'展开症状 9（恐惧症子表）文案'}))
    expect(screen.getByText(/示例玩家即时：恐惧/)).toBeVisible()

    fireEvent.click(screen.getByRole('tab',{name:'总结疯狂'}))
    expect(screen.queryByText(/示例玩家总结：恐惧/)).not.toBeInTheDocument()
    fireEvent.click(screen.getByRole('button',{name:'展开症状 9（恐惧症子表）文案'}))
    expect(screen.getByText(/示例玩家总结：恐惧（Phobia）/)).toBeVisible()

    fireEvent.click(screen.getByRole('tab',{name:'永久疯狂'}))
    fireEvent.click(screen.getByRole('button',{name:'展开永久疯狂文案'}))
    expect(screen.getByText('示例玩家进入永久性疯狂。')).toBeVisible()
  })

  it('uses the selected insanity symptom metadata in every default preview',async()=>{
    const events=[{
      id:'insanity_realtime' as const,
      label:'即时疯狂',
      description:'.ti',
      variables:['name','symptom_roll','symptom_title','symptom_description','duration','duration_unit','secondary_detail'],
      levels:[
        {id:'symptom_1' as const,label:'症状 1（失忆）',preview_values:{symptom_roll:'1',symptom_title:'失忆',symptom_description:'忘记了最近发生的事情。',duration:'8',duration_unit:'轮',secondary_detail:''}},
        {id:'symptom_2' as const,label:'症状 2（假性残疾）',preview_values:{symptom_roll:'2',symptom_title:'假性残疾',symptom_description:'暂时失去一种感官。',duration:'8',duration_unit:'轮',secondary_detail:''}},
      ],
    }]
    const templates=[
      {id:'44444444-4444-4444-4444-444444444444',event_kind:'insanity_realtime',success_level:'symptom_1',template_text:'{name}即时：{symptom_title} · {symptom_description}',image_asset_id:null,enabled:true,position:0,is_default:true,updated_at:'2026-08-05T00:00:00Z'},
      {id:'55555555-5555-5555-5555-555555555555',event_kind:'insanity_realtime',success_level:'symptom_2',template_text:'{name}即时：{symptom_title} · {symptom_description}',image_asset_id:null,enabled:true,position:0,is_default:true,updated_at:'2026-08-05T00:00:00Z'},
    ]
    vi.stubGlobal('fetch',vi.fn(async(input:RequestInfo|URL)=>{
      if(String(input).endsWith('/reply-templates'))return new Response(JSON.stringify({events,templates}),{status:200,headers:{'content-type':'application/json'}})
      throw new Error('unexpected request: '+String(input))
    }))

    renderWithQuery(<ReplyTemplateManager/>)
    expect(await screen.findByText('症状 1（失忆）',{exact:true})).toBeVisible()
    fireEvent.click(screen.getByRole('button',{name:'展开症状 1（失忆）文案'}))
    expect(screen.getByText('示例玩家即时：失忆 · 忘记了最近发生的事情。')).toBeVisible()
    fireEvent.click(screen.getByRole('button',{name:'展开症状 2（假性残疾）文案'}))
    expect(screen.getByText('示例玩家即时：假性残疾 · 暂时失去一种感官。')).toBeVisible()
  })

  it('only exposes the hidden-roll result variable for the private result slot',async()=>{
    const events=[{
      id:'hidden_roll' as const,
      label:'暗骰',
      description:'暗骰私聊结果与群内投递提示',
      variables:['name'],
      levels:[
        {id:'private_result' as const,label:'私聊结果',variables:['name','group_id','result']},
        {id:'delivered' as const,label:'群内私发成功提示',variables:['name']},
        {id:'delivery_failed' as const,label:'群内私发失败提示',variables:['name']},
        {id:'official_notice' as const,label:'QQ 官方降级提示',variables:['name']},
      ],
    }]
    vi.stubGlobal('fetch',vi.fn(async(input:RequestInfo|URL)=>{
      const url=String(input)
      if(url.endsWith('/reply-templates'))return new Response(JSON.stringify({events,templates:[]}),{status:200,headers:{'content-type':'application/json'}})
      throw new Error('unexpected request: '+url)
    }))

    renderWithQuery(<ReplyTemplateManager/>)
    const privateLevel=await screen.findByText('私聊结果',{exact:true})
    fireEvent.click(within(privateLevel.closest('.reply-pool-level')!).getByRole('button',{name:'添加'}))
    const privateDialog=await screen.findByRole('dialog',{name:'添加私聊结果文案'})
    expect(within(privateDialog).getByRole('option',{name:'{result}'})).toBeInTheDocument()
    fireEvent.click(within(privateDialog).getByRole('button',{name:'取消'}))

    const deliveredLevel=screen.getByText('群内私发成功提示',{exact:true})
    fireEvent.click(within(deliveredLevel.closest('.reply-pool-level')!).getByRole('button',{name:'添加'}))
    const noticeDialog=await screen.findByRole('dialog',{name:'添加群内私发成功提示文案'})
    expect(within(noticeDialog).queryByRole('option',{name:'{result}'})).not.toBeInTheDocument()
  })

  it('documents deck as a public draw alias while keeping drawh private',()=>{
    renderWithQuery(<CommandManualPage/>)

    expect(screen.getByText('.draw / .deck')).toBeInTheDocument()
    expect(screen.getByText('.draw 牌堆名 / .deck 牌堆名')).toBeInTheDocument()
    expect(screen.getByText('.drawh 牌堆名')).toBeInTheDocument()
    expect(screen.getByText('私密抽取；OneBot 私聊，QQ 官方进入 KP 私密事件')).toBeInTheDocument()
    expect(screen.getByText('.ti')).toBeInTheDocument()
    expect(screen.getByText(/抽取即时症状与 1d10 轮持续时间/)).toBeInTheDocument()
  })
})
