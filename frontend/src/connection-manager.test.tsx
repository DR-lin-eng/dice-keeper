import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { GroupsPage } from './App'
import type { BotConnection, User } from './types'

const owner:User={
  id:'11111111-1111-1111-1111-111111111111',
  username:'owner',
  display_name:'站点所有者',
  role:'owner',
  created_at:'2026-07-29T00:00:00Z',
}

const managedConnection:BotConnection={
  id:'22222222-2222-2222-2222-222222222222',
  name:'QQ账号',
  kind:'one_bot11',
  enabled:true,
  status:'connected',
  capabilities:{receives_all_group_messages:true,requires_bot_mention:false},
  config:{managed:true,self_id:'12345678',nickname:'夜骰测试号'},
  last_seen_at:'2026-07-29T12:00:00Z',
  created_at:'2026-07-29T11:00:00Z',
}

const secondManagedConnection:BotConnection={
  id:'33333333-3333-3333-3333-333333333333',
  name:'备用骰子',
  kind:'one_bot11',
  enabled:true,
  status:'waiting_for_login',
  capabilities:{receives_all_group_messages:true,requires_bot_mention:false},
  config:{managed:true,managed_slot:'2'},
  created_at:'2026-07-29T11:30:00Z',
}

function renderPage(){
  const client=new QueryClient({defaultOptions:{queries:{retry:false},mutations:{retry:false}}})
  return render(<QueryClientProvider client={client}><GroupsPage user={owner}/></QueryClientProvider>)
}

function json(value:unknown,status=200){
  return new Response(JSON.stringify(value),{status,headers:{'content-type':'application/json'}})
}

describe('QQ connection manager',()=>{
  beforeEach(()=>{document.cookie='dice_csrf=test-token; path=/'})
  afterEach(()=>{cleanup();vi.unstubAllGlobals();vi.restoreAllMocks()})

  it('separates QQ account setup and shows a truthful unavailable state without manual credentials',async()=>{
    vi.stubGlobal('fetch',vi.fn(async(input:RequestInfo|URL)=>{
      const url=String(input)
      if(url.endsWith('/connections/personal-qq/status'))return json({available:false,state:'unavailable',message:'当前部署未启用本机 QQ 组件。'})
      if(url.endsWith('/connections'))return json([])
      if(url.endsWith('/groups'))return json([])
      throw new Error('unexpected request: '+url)
    }))

    renderPage()
    fireEvent.click(await screen.findByRole('button',{name:'添加机器人'}))
    const dialog=screen.getByRole('dialog',{name:'添加机器人'})

    expect(within(dialog).getByRole('tab',{name:'QQ账号'})).toHaveAttribute('aria-selected','true')
    expect(within(dialog).getByRole('tab',{name:'QQ官方机器人'})).toHaveAttribute('aria-selected','false')
    expect(within(dialog).queryByLabelText(/机器人 QQ 号/)).not.toBeInTheDocument()
    expect(within(dialog).queryByLabelText(/Token/)).not.toBeInTheDocument()
    await within(dialog).findByText('本机 QQ 组件尚未启用')
    expect(within(dialog).getByRole('button',{name:'启动 QQ 登录'})).toBeDisabled()
    expect(within(dialog).getByText('当前部署未启用本机 QQ 组件。')).toBeVisible()
  })

  it('starts managed QQ only after risk acknowledgement and never submits self_id or token',async()=>{
    let currentConnections:BotConnection[]=[]
    const fetchMock=vi.fn(async(input:RequestInfo|URL,init?:RequestInit)=>{
      const url=String(input)
      if(url.endsWith(`/connections/${managedConnection.id}/personal-qq/status`))return json({
        available:true,
        deployment:'docker',
        component:'NapCat',
        component_version:'v4.18.13',
        connection_id:managedConnection.id,
        slot:'1',
        state:'login_required',
        message:'请使用手机 QQ 扫码登录。',
        qrcode_available:true,
        qrcode_updated_at:'3a6f5ed6d1a4cbe2',
      })
      if(url.endsWith('/connections/personal-qq/status'))return json({
        available:true,
        can_add:true,
        capacity:2,
        used:0,
        deployment:'docker',
        component:'NapCat',
        component_version:'v4.18.13',
        state:'ready',
        message:'Docker 组件已就绪。',
        qrcode_available:false,
      })
      if(url.endsWith('/connections')&&init?.method==='POST'){
        currentConnections=[{...managedConnection,name:'周末骰子',status:'waiting_for_login',config:{managed:true,managed_slot:'1'}}]
        return json(currentConnections[0])
      }
      if(url.endsWith('/connections'))return json(currentConnections)
      if(url.endsWith('/groups'))return json([])
      throw new Error('unexpected request: '+url)
    })
    vi.stubGlobal('fetch',fetchMock)

    renderPage()
    fireEvent.click(await screen.findByRole('button',{name:'添加机器人'}))
    const dialog=screen.getByRole('dialog',{name:'添加机器人'})
    await within(dialog).findByText('Docker QQ 组件已就绪')
    expect(within(dialog).getByText('NapCat v4.18.13')).toBeVisible()
    expect(within(dialog).queryByLabelText(/机器人 QQ 号/)).not.toBeInTheDocument()
    expect(within(dialog).queryByLabelText(/Token/)).not.toBeInTheDocument()
    fireEvent.change(within(dialog).getByLabelText('QQ 账号连接名称'),{target:{value:'周末骰子'}})
    const start=within(dialog).getByRole('button',{name:'启动 QQ 登录'})
    expect(start).toBeDisabled()
    fireEvent.click(within(dialog).getByLabelText('我了解账号风控风险，并确认使用有权登录的 QQ 账号'))
    expect(start).toBeEnabled()
    fireEvent.click(start)

    await waitFor(()=>expect(fetchMock).toHaveBeenCalledWith(
      '/api/v1/connections',
      expect.objectContaining({
        method:'POST',
        body:JSON.stringify({
          name:'周末骰子',
          kind:'one_bot11',
          credentials:{},
          capabilities:{},
          config:{managed:true,risk_acknowledged:true},
        }),
      }),
    ))
    const createCall=fetchMock.mock.calls.find(([input,init])=>String(input).endsWith('/connections')&&init?.method==='POST')
    const payload=JSON.parse(String(createCall?.[1]?.body))
    expect(payload.config).not.toHaveProperty('self_id')
    expect(JSON.stringify(payload)).not.toMatch(/token/i)
    const managedDialog=await screen.findByRole('dialog',{name:'管理 QQ账号'})
    const qrcode=await within(managedDialog).findByRole('img',{name:'QQ 登录二维码'})
    expect(qrcode).toHaveAttribute('src',`/api/v1/connections/${managedConnection.id}/personal-qq/qrcode?t=3a6f5ed6d1a4cbe2`)
  })

  it('keeps the official robot form separate and submits only official credentials',async()=>{
    const fetchMock=vi.fn(async(input:RequestInfo|URL,init?:RequestInit)=>{
      const url=String(input)
      if(url.endsWith('/connections')&&init?.method==='POST')return json({id:'official-id',name:'开放平台机器人',kind:'qq_official',enabled:true})
      if(url.endsWith('/connections'))return json([])
      if(url.endsWith('/groups'))return json([])
      throw new Error('unexpected request: '+url)
    })
    vi.stubGlobal('fetch',fetchMock)

    renderPage()
    fireEvent.click(await screen.findByRole('button',{name:'添加机器人'}))
    const dialog=screen.getByRole('dialog',{name:'添加机器人'})
    fireEvent.click(within(dialog).getByRole('tab',{name:'QQ官方机器人'}))
    fireEvent.change(within(dialog).getByLabelText('连接名称'),{target:{value:'开放平台机器人'}})
    fireEvent.change(within(dialog).getByLabelText('QQ AppID'),{target:{value:'10001'}})
    fireEvent.change(within(dialog).getByLabelText('ClientSecret'),{target:{value:'secret-value'}})
    fireEvent.click(within(dialog).getByRole('button',{name:'加密保存'}))

    await waitFor(()=>expect(fetchMock).toHaveBeenCalledWith(
      '/api/v1/connections',
      expect.objectContaining({
        method:'POST',
        body:JSON.stringify({
          name:'开放平台机器人',
          kind:'qq_official',
          credentials:{app_id:'10001',client_secret:'secret-value',sandbox:false},
          capabilities:{receives_all_group_messages:false},
          config:{},
        }),
      }),
    ))
  })

  it('allows an administrator to replace official credentials after key rotation',async()=>{
    const officialConnection:BotConnection={
      id:'official-id',
      name:'开放平台机器人',
      kind:'qq_official',
      enabled:true,
      status:'error',
      capabilities:{requires_bot_mention:true},
      config:{},
      created_at:'2026-07-29T11:00:00Z',
    }
    const fetchMock=vi.fn(async(input:RequestInfo|URL,init?:RequestInit)=>{
      const url=String(input)
      if(url.endsWith('/connections/official-id/credentials'))return json({...officialConnection,status:'reconnecting'})
      if(url.endsWith('/connections'))return json([officialConnection])
      if(url.endsWith('/groups'))return json([])
      throw new Error('unexpected request: '+url)
    })
    vi.stubGlobal('fetch',fetchMock)

    renderPage()
    const panel=await screen.findByRole('region',{name:'机器人账号'})
    await within(panel).findByText('开放平台机器人')
    fireEvent.click(within(panel).getByRole('button',{name:'更新 QQ 官方凭据'}))
    const dialog=screen.getByRole('dialog',{name:'更新 QQ官方机器人'})
    fireEvent.change(within(dialog).getByLabelText('QQ AppID'),{target:{value:'20002'}})
    fireEvent.change(within(dialog).getByLabelText('ClientSecret'),{target:{value:'rotated-secret'}})
    fireEvent.click(within(dialog).getByRole('button',{name:'更新并重新连接'}))

    await waitFor(()=>expect(fetchMock).toHaveBeenCalledWith(
      '/api/v1/connections/official-id/credentials',
      expect.objectContaining({
        method:'POST',
        body:JSON.stringify({app_id:'20002',client_secret:'rotated-secret',sandbox:false}),
      }),
    ))
  })

  it('retries managed QQ with only the required risk acknowledgement',async()=>{
    const waitingConnection={...managedConnection,status:'waiting_for_login'}
    const fetchMock=vi.fn(async(input:RequestInfo|URL,init?:RequestInit)=>{
      const url=String(input)
      if(url.endsWith(`/connections/${managedConnection.id}/personal-qq/status`)&&init?.method==='POST')return json({available:true,state:'login_required',message:'请完成 QQ 登录。'})
      if(url.endsWith(`/connections/${managedConnection.id}/personal-qq/status`))return json({available:true,state:'failed',message:'登录进程已退出。',qrcode_available:false})
      if(url.endsWith('/connections'))return json([waitingConnection])
      if(url.endsWith('/groups'))return json([])
      throw new Error('unexpected request: '+url)
    })
    vi.stubGlobal('fetch',fetchMock)

    renderPage()
    const panel=await screen.findByRole('region',{name:'机器人账号'})
    fireEvent.click(await within(panel).findByRole('button',{name:'管理 QQ 账号：QQ账号'}))
    const dialog=screen.getByRole('dialog',{name:'管理 QQ账号'})
    const retry=await within(dialog).findByRole('button',{name:'重新启动 QQ 登录'})
    await waitFor(()=>expect(retry).toBeEnabled())
    fireEvent.click(retry)

    await waitFor(()=>expect(fetchMock).toHaveBeenCalledWith(
      `/api/v1/connections/${managedConnection.id}/personal-qq/status`,
      expect.objectContaining({
        method:'POST',
        body:JSON.stringify({risk_acknowledged:true}),
      }),
    ))
    const retryCall=fetchMock.mock.calls.find(([input,init])=>String(input).endsWith(`/connections/${managedConnection.id}/personal-qq/status`)&&init?.method==='POST')
    expect(JSON.parse(String(retryCall?.[1]?.body))).toEqual({risk_acknowledged:true})
  })

  it('shows the managed QQ login qrcode with its cache version while login is pending',async()=>{
    const waitingConnection={...managedConnection,status:'waiting_for_login'}
    vi.stubGlobal('fetch',vi.fn(async(input:RequestInfo|URL)=>{
      const url=String(input)
      if(url.endsWith(`/connections/${managedConnection.id}/personal-qq/status`))return json({
        available:true,
        state:'login_required',
        message:'请使用手机 QQ 扫码登录。',
        qrcode_available:true,
        qrcode_updated_at:1785375402000,
      })
      if(url.endsWith('/connections'))return json([waitingConnection])
      if(url.endsWith('/groups'))return json([])
      throw new Error('unexpected request: '+url)
    }))

    renderPage()
    const panel=await screen.findByRole('region',{name:'机器人账号'})
    fireEvent.click(await within(panel).findByRole('button',{name:'管理 QQ 账号：QQ账号'}))
    const dialog=screen.getByRole('dialog',{name:'管理 QQ账号'})
    const qrcode=await within(dialog).findByRole('img',{name:'QQ 登录二维码'})

    expect(qrcode).toHaveAttribute('src',`/api/v1/connections/${managedConnection.id}/personal-qq/qrcode?t=1785375402000`)
    expect(within(dialog).getByText('使用手机 QQ 扫码登录')).toBeVisible()
  })

  it('shows a logged-in but not-yet-connected state while OneBot is catching up',async()=>{
    const waitingConnection={...managedConnection,status:'waiting_for_login'}
    vi.stubGlobal('fetch',vi.fn(async(input:RequestInfo|URL)=>{
      const url=String(input)
      if(url.endsWith(`/connections/${managedConnection.id}/personal-qq/status`))return json({
        available:true,
        deployment:'docker',
        state:'running',
        message:'QQ 已在 Docker 组件中登录，正在等待 OneBot 连接',
        qrcode_available:true,
        qrcode_updated_at:1785375402000,
      })
      if(url.endsWith('/connections'))return json([waitingConnection])
      if(url.endsWith('/groups'))return json([])
      throw new Error('unexpected request: '+url)
    }))

    renderPage()
    const panel=await screen.findByRole('region',{name:'机器人账号'})
    fireEvent.click(await within(panel).findByRole('button',{name:'管理 QQ 账号：QQ账号'}))
    const dialog=screen.getByRole('dialog',{name:'管理 QQ账号'})
    expect(await within(dialog).findByText('QQ 已登录，正在连接夜骰')).toBeVisible()
    expect(within(dialog).getByText('QQ 已在 Docker 组件中登录，正在等待 OneBot 连接')).toBeVisible()
    expect(within(dialog).queryByRole('img',{name:'QQ 登录二维码'})).not.toBeInTheDocument()
    expect(within(dialog).getByRole('button',{name:'重试 OneBot 连接'})).toBeEnabled()
  })

  it('adds a second named QQ account and keeps that connection selected for login',async()=>{
    let currentConnections:BotConnection[]=[managedConnection]
    const created={...secondManagedConnection,name:'调查员备用骰'}
    const fetchMock=vi.fn(async(input:RequestInfo|URL,init?:RequestInit)=>{
      const url=String(input)
      if(url.endsWith(`/connections/${created.id}/personal-qq/status`))return json({
        available:true,
        deployment:'docker',
        component:'NapCat Docker',
        connection_id:created.id,
        slot:'2',
        state:'login_required',
        message:'第二个 QQ 槽位等待扫码。',
        qrcode_available:true,
        qrcode_updated_at:1785375500000,
      })
      if(url.endsWith('/connections/personal-qq/status'))return json({
        available:true,
        can_add:true,
        capacity:2,
        used:1,
        deployment:'docker',
        component:'NapCat Docker',
        state:'ready',
        message:'还有一个空闲槽位。',
        qrcode_available:false,
      })
      if(url.endsWith('/connections')&&init?.method==='POST'){
        currentConnections=[...currentConnections,created]
        return json(created)
      }
      if(url.endsWith('/connections'))return json(currentConnections)
      if(url.endsWith('/groups'))return json([])
      throw new Error('unexpected request: '+url)
    })
    vi.stubGlobal('fetch',fetchMock)

    renderPage()
    fireEvent.click(await screen.findByRole('button',{name:'添加机器人'}))
    const addDialog=screen.getByRole('dialog',{name:'添加机器人'})
    expect(await within(addDialog).findByText('已使用 1 / 2 个')).toBeVisible()
    fireEvent.change(within(addDialog).getByLabelText('QQ 账号连接名称'),{target:{value:'调查员备用骰'}})
    fireEvent.click(within(addDialog).getByLabelText('我了解账号风控风险，并确认使用有权登录的 QQ 账号'))
    fireEvent.click(within(addDialog).getByRole('button',{name:'启动 QQ 登录'}))

    const manageDialog=await screen.findByRole('dialog',{name:'管理 QQ账号'})
    const qrcode=await within(manageDialog).findByRole('img',{name:'QQ 登录二维码'})
    expect(qrcode).toHaveAttribute('src',`/api/v1/connections/${created.id}/personal-qq/qrcode?t=1785375500000`)
    await waitFor(()=>expect(fetchMock).toHaveBeenCalledWith(
      '/api/v1/connections',
      expect.objectContaining({method:'POST',body:expect.stringContaining('调查员备用骰')}),
    ))
    const panel=screen.getByRole('region',{name:'机器人账号'})
    expect(within(panel).getByRole('button',{name:'管理 QQ 账号：QQ账号'})).toBeVisible()
    expect(within(panel).getByRole('button',{name:'管理 QQ 账号：调查员备用骰'})).toBeVisible()
  })

  it('reports a full managed QQ pool and does not allow another account to be created',async()=>{
    const fetchMock=vi.fn(async(input:RequestInfo|URL,_init?:RequestInit)=>{
      const url=String(input)
      if(url.endsWith('/connections/personal-qq/status'))return json({
        available:true,
        can_add:false,
        capacity:2,
        used:2,
        deployment:'docker',
        component:'NapCat Docker',
        state:'capacity_full',
        message:'QQ 账号槽位已用满；可以管理、删除或更换现有账号。',
        qrcode_available:false,
      })
      if(url.endsWith('/connections'))return json([managedConnection,secondManagedConnection])
      if(url.endsWith('/groups'))return json([])
      throw new Error('unexpected request: '+url)
    })
    vi.stubGlobal('fetch',fetchMock)

    renderPage()
    fireEvent.click(await screen.findByRole('button',{name:'添加机器人'}))
    const dialog=screen.getByRole('dialog',{name:'添加机器人'})
    expect(await within(dialog).findByText('已使用 2 / 2 个')).toBeVisible()
    expect(within(dialog).getByText('槽位已满')).toBeVisible()
    expect(within(dialog).getByText(/QQ 账号槽位已用满/)).toBeVisible()
    expect(within(dialog).queryByLabelText('QQ 账号连接名称')).not.toBeInTheDocument()
    expect(within(dialog).getByRole('button',{name:'启动 QQ 登录'})).toBeDisabled()
    expect(fetchMock.mock.calls.some(([input,init])=>String(input).endsWith('/connections')&&init?.method==='POST')).toBe(false)
  })

  it('switches and deletes only the selected managed QQ connection after confirmation',async()=>{
    const confirm=vi.spyOn(window,'confirm').mockReturnValueOnce(false).mockReturnValueOnce(true).mockReturnValueOnce(true)
    const fetchMock=vi.fn(async(input:RequestInfo|URL,init?:RequestInit)=>{
      const url=String(input)
      if(url.endsWith(`/connections/${secondManagedConnection.id}/personal-qq/switch`))return json({requested:true,state:'requested'})
      if(url.endsWith(`/connections/${secondManagedConnection.id}`)&&init?.method==='DELETE')return new Response(null,{status:204})
      if(url.endsWith(`/connections/${secondManagedConnection.id}/personal-qq/status`))return json({
        available:true,
        deployment:'docker',
        connection_id:secondManagedConnection.id,
        slot:'2',
        state:'login_required',
        message:'等待扫码。',
        qrcode_available:false,
      })
      if(url.endsWith('/connections'))return json([managedConnection,secondManagedConnection])
      if(url.endsWith('/groups'))return json([])
      throw new Error('unexpected request: '+url)
    })
    vi.stubGlobal('fetch',fetchMock)

    renderPage()
    const panel=await screen.findByRole('region',{name:'机器人账号'})
    fireEvent.click(await within(panel).findByRole('button',{name:'管理 QQ 账号：备用骰子'}))
    const dialog=screen.getByRole('dialog',{name:'管理 QQ账号'})
    const switchButton=await within(dialog).findByRole('button',{name:'更换 QQ 账号'})

    fireEvent.click(switchButton)
    expect(fetchMock.mock.calls.some(([input])=>String(input).includes('/personal-qq/switch'))).toBe(false)
    fireEvent.click(switchButton)
    await waitFor(()=>expect(fetchMock).toHaveBeenCalledWith(
      `/api/v1/connections/${secondManagedConnection.id}/personal-qq/switch`,
      expect.objectContaining({method:'POST'}),
    ))

    fireEvent.click(within(dialog).getByRole('button',{name:'删除连接'}))
    await waitFor(()=>expect(fetchMock).toHaveBeenCalledWith(
      `/api/v1/connections/${secondManagedConnection.id}`,
      expect.objectContaining({method:'DELETE'}),
    ))
    expect(fetchMock.mock.calls.some(([input,init])=>String(input).endsWith(`/${managedConnection.id}`)&&init?.method==='DELETE')).toBe(false)
    expect(confirm).toHaveBeenCalledTimes(3)
  })

  it('keeps group synchronization scoped to the managed QQ row that opened it',async()=>{
    const connectedSecond:BotConnection={
      ...secondManagedConnection,
      status:'connected',
      config:{...secondManagedConnection.config,self_id:'87654321',nickname:'备用测试号'},
      last_seen_at:'2026-07-29T12:05:00Z',
    }
    const fetchMock=vi.fn(async(input:RequestInfo|URL,init?:RequestInit)=>{
      const url=String(input)
      if(url.endsWith('/groups/sync/preview')){
        const connectionId=JSON.parse(String(init?.body)).connection_id
        return json({
          connection:{id:connectionId,name:'测试连接',kind:'one_bot11'},
          capability:{mode:'live_list',message:'已读取当前账号加入的群。'},
          candidates:[],
        })
      }
      if(url.endsWith('/connections'))return json([managedConnection,connectedSecond])
      if(url.endsWith('/groups'))return json([])
      throw new Error('unexpected request: '+url)
    })
    vi.stubGlobal('fetch',fetchMock)

    renderPage()
    const panel=await screen.findByRole('region',{name:'机器人账号'})
    const syncButtons=await within(panel).findAllByRole('button',{name:'同步群'})
    expect(syncButtons).toHaveLength(2)
    fireEvent.click(syncButtons[1])
    let dialog=screen.getByRole('dialog',{name:'同步机器人群列表'})
    fireEvent.click(within(dialog).getByRole('button',{name:'读取可同步群'}))
    await within(dialog).findByText('实时群列表')
    let previewCalls=fetchMock.mock.calls.filter(([input])=>String(input).endsWith('/groups/sync/preview'))
    expect(JSON.parse(String(previewCalls.at(-1)?.[1]?.body))).toEqual({connection_id:connectedSecond.id})

    fireEvent.click(within(dialog).getByRole('button',{name:'关闭'}))
    fireEvent.click(syncButtons[0])
    dialog=screen.getByRole('dialog',{name:'同步机器人群列表'})
    fireEvent.click(within(dialog).getByRole('button',{name:'读取可同步群'}))
    await within(dialog).findByText('实时群列表')
    previewCalls=fetchMock.mock.calls.filter(([input])=>String(input).endsWith('/groups/sync/preview'))
    expect(JSON.parse(String(previewCalls.at(-1)?.[1]?.body))).toEqual({connection_id:managedConnection.id})
  })

  it('shows the auto-detected managed account and opens one-click group synchronization',async()=>{
    const fetchMock=vi.fn(async(input:RequestInfo|URL,init?:RequestInit)=>{
      const url=String(input)
      if(url.endsWith('/groups/sync/preview'))return json({
        connection:{id:managedConnection.id,name:managedConnection.name,kind:'one_bot11'},
        capability:{mode:'live_list',message:'已读取当前账号加入的群。'},
        candidates:[],
      })
      if(url.endsWith('/connections'))return json([managedConnection])
      if(url.endsWith('/groups'))return json([])
      throw new Error('unexpected request: '+url)
    })
    vi.stubGlobal('fetch',fetchMock)

    renderPage()
    const panel=await screen.findByRole('region',{name:'机器人账号'})
    expect(await within(panel).findByText('夜骰测试号')).toBeVisible()
    expect(within(panel).getByText(/QQ 12345678/)).toBeVisible()
    expect(within(panel).getByText(/由夜骰托管/)).toBeVisible()
    expect(within(panel).getByText('在线')).toBeVisible()
    fireEvent.click(within(panel).getByRole('button',{name:'同步群'}))
    const dialog=screen.getByRole('dialog',{name:'同步机器人群列表'})
    fireEvent.click(within(dialog).getByRole('button',{name:'读取可同步群'}))

    await within(dialog).findByText('实时群列表')
    const previewCall=fetchMock.mock.calls.find(([input])=>String(input).endsWith('/groups/sync/preview'))
    expect(JSON.parse(String(previewCall?.[1]?.body))).toEqual({connection_id:managedConnection.id})
  })
})
