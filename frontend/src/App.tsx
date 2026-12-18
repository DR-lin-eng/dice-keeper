import { FormEvent, ReactNode, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import { type QueryClient, useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Link, NavLink, Navigate, Route, Routes, useLocation, useNavigate, useParams } from './router'
import {
  Activity, Archive, Bot, BrainCircuit, ChevronDown, ChevronRight, ChevronUp, CircleHelp, ClipboardList, Database,
  Dices, DoorOpen, Download, FileClock, Gauge, KeyRound, LayoutDashboard, Library, ListChecks,
  LockKeyhole, LockOpen, Menu, MessageSquareText, MonitorCog, Network, NotebookTabs, PanelLeftClose, Plus, Power, QrCode, Radio,
  RefreshCw, Repeat2, Search, Send, Settings, ShieldCheck, Sparkles, Users, UserRoundCog, X, Check, Undo2,
  BookOpenText, Copy, ShieldAlert, Trash2,
  ArrowLeft, ImagePlus, Pencil, Save, Upload,
} from 'lucide-react'
import { api, ApiError, downloadApiFile, streamAi } from './api'
import { CqMessage } from './cq-message'
import type { AiProfile, AuditEvent, BotConnection, Campaign, CampaignIdentity, Character, ChatMessage, Dashboard, Deck, DeckEntry, Group, GroupSyncImportResult, GroupSyncPreview, HiddenRollLog, KeywordReply, LibraryImportConflictMode, LibraryImportResult, LibraryPackage, PersonalQqRuntimeStatus, ReplyProfile, ReplyTemplate, ReplyTemplateCollection, ReplyTemplateEvent, ReplyTemplateLevel, RulePack, Suggestion, User, ValueHistory } from './types'

function cx(...values:Array<string|false|undefined|null>) { return values.filter(Boolean).join(' ') }
function fmtTime(value:string) { return new Intl.DateTimeFormat('zh-CN',{month:'numeric',day:'numeric',hour:'2-digit',minute:'2-digit'}).format(new Date(value)) }

export default function App() {
  const inviteToken = window.location.pathname.startsWith('/invite/') ? window.location.pathname.split('/').pop() : undefined
  const bootstrap = useQuery({queryKey:['bootstrap'],queryFn:()=>api<{bootstrapped:boolean}>('/bootstrap/status')})
  const me = useQuery({queryKey:['me'],queryFn:()=>api<{user:User}>('/auth/me'),enabled:bootstrap.data?.bootstrapped===true,retry:false})
  if (inviteToken) return <InviteScreen token={inviteToken}/>
  if (bootstrap.isPending) return <Splash />
  if (bootstrap.isError) return <FatalState message="服务端暂时不可用" />
  if (!bootstrap.data.bootstrapped) return <SetupScreen />
  if (me.isPending) return <Splash />
  if (me.error instanceof ApiError && me.error.status === 401) return <LoginScreen />
  if (!me.data) return <FatalState message="无法读取登录状态" />
  return <Shell user={me.data.user} />
}

function InviteScreen({token}:{token:string}) {
  const invite=useQuery({queryKey:['invite',token],queryFn:()=>api<{role:string;group_name?:string;expires_at:string}>(`/invitations/${token}`),retry:false})
  const [error,setError]=useState('')
  const accept=useMutation({mutationFn:(value:object)=>api(`/invitations/${token}`,{method:'POST',body:JSON.stringify(value)}),onSuccess:()=>window.location.assign('/')})
  function submit(e:FormEvent<HTMLFormElement>){e.preventDefault();const data=new FormData(e.currentTarget);if(data.get('password')!==data.get('confirm')){setError('两次密码不一致');return}accept.mutate({username:data.get('username'),display_name:data.get('display_name'),password:data.get('password')},{onError:e=>setError(e.message)})}
  if(invite.isPending)return <Splash/>
  if(!invite.data)return <FatalState message="邀请已失效"/>
  return <main className="auth-shell"><section className="auth-panel"><div className="auth-brand"><span className="brand-mark"><Dices size={27}/></span><div><strong>夜骰</strong><span>{invite.data.group_name?`${invite.data.group_name} · KP 邀请`:'管理员邀请'}</span></div></div><h1>创建 KP 账号</h1><form onSubmit={submit} className="form-stack"><Field label="登录名" name="username" required/><Field label="显示名称" name="display_name" required/><Field label="密码" name="password" type="password" minLength={12} required/><Field label="确认密码" name="confirm" type="password" minLength={12} required/>{error&&<div className="form-error">{error}</div>}<button className="primary wide" disabled={accept.isPending}><KeyRound size={16}/>接受邀请</button></form></section></main>
}

function Splash() { return <main className="splash"><div className="brand-mark"><Dices size={30}/></div><span>夜骰正在连接</span></main> }
function FatalState({message}:{message:string}) { return <main className="auth-shell"><section className="auth-panel"><Activity size={26}/><h1>{message}</h1><button className="primary" onClick={()=>location.reload()}><RefreshCw size={16}/>重试</button></section></main> }

function SetupScreen() {
  const client=useQueryClient(); const [error,setError]=useState('')
  const mutation=useMutation({mutationFn:(payload:object)=>api('/bootstrap',{method:'POST',body:JSON.stringify(payload)}),onSuccess:()=>{client.invalidateQueries();location.assign('/')}})
  function submit(e:FormEvent<HTMLFormElement>){e.preventDefault();setError('');const data=new FormData(e.currentTarget);if(data.get('password')!==data.get('confirm')){setError('两次密码不一致');return}mutation.mutate({username:data.get('username'),display_name:data.get('display_name'),password:data.get('password')},{onError:e=>setError(e.message)})}
  return <main className="auth-shell"><section className="auth-panel setup-panel"><div className="auth-brand"><span className="brand-mark"><Dices size={27}/></span><div><strong>夜骰</strong><span>站点初始化</span></div></div><h1>创建站点所有者</h1><form onSubmit={submit} className="form-stack"><Field label="登录名" name="username" required autoComplete="username"/><Field label="显示名称" name="display_name" required/><Field label="密码" name="password" type="password" required minLength={12} autoComplete="new-password"/><Field label="确认密码" name="confirm" type="password" required minLength={12} autoComplete="new-password"/>{error&&<div className="form-error">{error}</div>}<button className="primary wide" disabled={mutation.isPending}><ShieldCheck size={17}/>{mutation.isPending?'正在初始化':'创建并进入工作台'}</button></form><div className="security-strip"><LockKeyhole size={16}/><span>密码使用 Argon2id 存储，站点不开放自助注册</span></div></section></main>
}

function LoginScreen() {
  const client=useQueryClient();const [error,setError]=useState('')
  const mutation=useMutation({mutationFn:(payload:object)=>api('/auth/login',{method:'POST',body:JSON.stringify(payload)}),onSuccess:()=>client.invalidateQueries({queryKey:['me']})})
  function submit(e:FormEvent<HTMLFormElement>){e.preventDefault();setError('');const data=new FormData(e.currentTarget);mutation.mutate({username:data.get('username'),password:data.get('password')},{onError:()=>setError('登录名或密码不正确')})}
  return <main className="auth-shell"><section className="auth-panel"><div className="auth-brand"><span className="brand-mark"><Dices size={27}/></span><div><strong>夜骰</strong><span>KP 工作台</span></div></div><h1>登录</h1><form onSubmit={submit} className="form-stack"><Field label="登录名" name="username" required autoComplete="username"/><Field label="密码" name="password" type="password" required autoComplete="current-password"/>{error&&<div className="form-error">{error}</div>}<button className="primary wide" disabled={mutation.isPending}><KeyRound size={17}/>进入工作台</button></form></section></main>
}

function Field(props:React.InputHTMLAttributes<HTMLInputElement>&{label:string}) { const {label,...input}=props;return <label className="field"><span>{label}</span><input {...input}/></label> }
function TextAreaField(props:React.TextareaHTMLAttributes<HTMLTextAreaElement>&{label:string}) { const {label,...input}=props;return <label className="field"><span>{label}</span><textarea {...input}/></label> }

const nav=[
  {to:'/',label:'总览',icon:LayoutDashboard,end:true},
  {to:'/groups',label:'群与机器人',icon:Network},
  {to:'/campaigns',label:'跑团',icon:NotebookTabs},
  {to:'/library',label:'资料库',icon:Library},
  {to:'/commands',label:'命令手册',icon:BookOpenText},
  {to:'/ai',label:'AI 配置',icon:BrainCircuit},
  {to:'/audit',label:'审计',icon:FileClock},
  {to:'/settings',label:'设置',icon:Settings},
]

function Shell({user}:{user:User}) {
  const [open,setOpen]=useState(false);const location=useLocation();const client=useQueryClient()
  useEffect(()=>setOpen(false),[location.pathname])
  const logout=useMutation({mutationFn:()=>api('/auth/logout',{method:'POST'}),onSuccess:()=>{client.clear();window.location.assign('/')}})
  return <div className="app-shell"><aside className={cx('sidebar',open&&'open')}><div className="sidebar-brand"><span className="brand-mark small"><Dices size={22}/></span><span>夜骰</span><button className="icon-button mobile-only" title="关闭导航" onClick={()=>setOpen(false)}><PanelLeftClose size={18}/></button></div><nav>{nav.map(({to,label,icon:Icon,end})=><NavLink key={to} to={to} end={end} className={({isActive})=>cx('nav-item',isActive&&'active')}><Icon size={18}/><span>{label}</span></NavLink>)}</nav><div className="sidebar-user"><div className="avatar">{user.display_name.slice(0,1)}</div><div><strong>{user.display_name}</strong><span>{roleName(user.role)}</span></div><button className="icon-button" title="退出登录" onClick={()=>logout.mutate()}><DoorOpen size={17}/></button></div></aside>{open&&<button className="scrim" aria-label="关闭导航" onClick={()=>setOpen(false)}/>}<div className="main-column"><header className="topbar"><button className="icon-button mobile-only" title="打开导航" onClick={()=>setOpen(true)}><Menu size={20}/></button><Breadcrumb/><div className="topbar-status"><span className="status-dot online"/>服务在线</div></header><main className="content"><Routes><Route path="/" element={<Overview/>}/><Route path="/groups" element={<GroupsPage user={user}/>}/><Route path="/campaigns" element={<CampaignsPage/>}/><Route path="/campaigns/:id" element={<CampaignDesk/>}/><Route path="/library" element={<LibraryPage user={user}/>}/><Route path="/library/decks/:id" element={<DeckDetailPage user={user}/>}/><Route path="/commands" element={<CommandManualPage/>}/><Route path="/ai" element={<AiSettingsPage user={user}/>}/><Route path="/audit" element={<AuditPage user={user}/>}/><Route path="/settings" element={<SettingsPage user={user}/>}/><Route path="*" element={<Navigate to="/" replace/>}/></Routes></main></div></div>
}
function roleName(role:User['role']){return role==='owner'?'站点所有者':role==='admin'?'管理员':'KP'}
function Breadcrumb(){const location=useLocation();const item=nav.find(v=>v.to===location.pathname);return <div className="breadcrumb"><span>{item?.label??(location.pathname.startsWith('/campaigns/')?'跑团工作台':'夜骰')}</span></div>}

type BotAdminKeyStatus={available:boolean;issued_at?:string|null;grant_count:number;configured?:boolean;rotated_at?:string|null}
export function BotAdminKeyCard(){
  const client=useQueryClient()
  const me=useQuery({queryKey:['me'],queryFn:()=>api<{user:User}>('/auth/me'),retry:false})
  const canManage=me.data?.user.role==='owner'||me.data?.user.role==='admin'
  const status=useQuery({queryKey:['bot-admin-key'],queryFn:()=>api<BotAdminKeyStatus>('/bot-admin/key'),enabled:canManage,refetchInterval:5000})
  const [plainKey,setPlainKey]=useState('')
  const issue=useMutation({mutationFn:()=>api<BotAdminKeyStatus&{key:string}>('/bot-admin/key',{method:'POST'}),onSuccess:({key,...value})=>{client.setQueryData(['bot-admin-key'],value);setPlainKey(key);status.refetch()}})
  const available=status.data?.available??status.data?.configured??false
  const grantCount=status.data?.grant_count??0
  const issuedAt=status.data?.issued_at??status.data?.rotated_at
  useEffect(()=>{if(status.data&&!available)setPlainKey('')},[available,status.data])
  if(!canManage)return null
  function issueKey(){if(!available||window.confirm('获取新 Key 后，当前未使用的 Key 将立即失效，确认继续？'))issue.mutate()}
  const stateTitle=available?'授权 Key 待使用':grantCount>0?'当前没有可用授权 Key':'尚未获取授权 Key'
  const stateDetail=available?`${grantCount} 个已认证身份 · ${issuedAt?fmtTime(issuedAt):'时间未知'} · 成功认证后自动失效`:`${grantCount} 个已认证身份 · 每个 Key 仅能认证一个 QQ 身份`
  const issueLabel=available||grantCount>0?'获取新的 Key':'获取 Key'
  return <section className="panel bot-admin-key-card">
    <div className="settings-heading"><KeyRound size={19}/><div><h2>Bot 管理授权</h2><span>私聊机器人认证后，可在群内执行 .bot on / off</span></div></div>
    <div className="bot-admin-key-state"><div><strong>{stateTitle}</strong><span>{stateDetail}</span></div><button className="secondary" disabled={issue.isPending} onClick={issueKey}><RefreshCw className={issue.isPending?'spin':undefined} size={16}/>{issueLabel}</button></div>
    {plainKey&&<div className="bot-admin-key-result" role="status"><div><strong>请立即使用此一次性 Key</strong><span>用需要授权的 QQ 私聊机器人发送 <code>auth {plainKey}</code></span></div><button className="secondary small" onClick={()=>navigator.clipboard.writeText(`auth ${plainKey}`)}><Copy size={14}/>复制认证命令</button></div>}
    {issue.error&&<div className="form-error">{issue.error.message}</div>}
  </section>
}

function PageHeader({title,meta,actions}:{title:string;meta?:string;actions?:ReactNode}){return <><header className="page-header"><div><h1>{title}</h1>{meta&&<p>{meta}</p>}</div>{actions&&<div className="page-actions">{actions}</div>}</header>{title==='总览'&&<BotAdminKeyCard/>}</>}
function LoadingRows(){return <div className="loading-rows"><i/><i/><i/></div>}
function Empty({icon:Icon=CircleHelp,title,action}:{icon?:typeof CircleHelp;title:string;action?:ReactNode}){return <div className="empty"><Icon size={25}/><strong>{title}</strong>{action}</div>}
function Badge({children,tone='neutral'}:{children:ReactNode;tone?:'neutral'|'good'|'warn'|'danger'|'accent'}){return <span className={`badge ${tone}`}>{children}</span>}

function Overview(){
  const dashboard=useQuery({queryKey:['dashboard'],queryFn:()=>api<Dashboard>('/dashboard')})
  if(dashboard.isPending)return <><PageHeader title="总览"/><LoadingRows/></>
  if(!dashboard.data)return <FatalState message="无法读取总览"/>
  const data=dashboard.data
  return <><PageHeader title="总览" meta={new Intl.DateTimeFormat('zh-CN',{dateStyle:'full'}).format(new Date())}/><section className="metric-grid"><Metric icon={Radio} label="在线机器人" value={data.connected_bots} tone="green"/><Metric icon={NotebookTabs} label="进行中的团" value={data.active_campaigns.length} tone="red"/><Metric icon={MessageSquareText} label="今日消息" value={data.messages_today} tone="gold"/><Metric icon={ListChecks} label="待确认建议" value={data.pending_suggestions} tone="teal"/></section><section className="split-layout"><div className="panel"><div className="panel-title"><h2>进行中的跑团</h2><Link to="/campaigns">全部<ChevronRight size={15}/></Link></div>{data.active_campaigns.length?data.active_campaigns.map(c=><Link className="campaign-row" to={`/campaigns/${c.id}`} key={c.id}><span className="campaign-symbol"><Dices size={18}/></span><div><strong>{c.name}</strong><span>{c.rule_pack.toUpperCase()} · {fmtTime(c.started_at)}</span></div><Badge tone="good">进行中</Badge><ChevronRight size={17}/></Link>):<Empty icon={Archive} title="暂无进行中的跑团"/>}</div><div className="panel"><div className="panel-title"><h2>群状态</h2><Link to="/groups">管理<ChevronRight size={15}/></Link></div>{data.groups.length?data.groups.slice(0,6).map(g=><div className="group-compact" key={g.id}><div><strong>{g.name}</strong><span>{g.member_count} 名团员 · {g.rule_pack.toUpperCase()}</span></div><span className={cx('status-dot',g.recording_enabled?'recording':'idle')} title={g.recording_enabled?'正在记录':'未记录'}/></div>):<Empty icon={Users} title="尚未接入 QQ 群"/>}</div></section></>
}
function Metric({icon:Icon,label,value,tone}:{icon:typeof Radio;label:string;value:number;tone:string}){return <div className="metric"><span className={`metric-icon ${tone}`}><Icon size={19}/></span><div><span>{label}</span><strong>{value.toLocaleString()}</strong></div></div>}

async function refreshCreatedGroups(client:QueryClient){
  // A slow first GET can still contain the list from before the mutation.
  // Invalidate alone would reuse that pending request when the cache is empty.
  await client.cancelQueries({queryKey:['groups']})
  await Promise.all(['groups','campaigns','dashboard'].map(key=>client.invalidateQueries({queryKey:[key]})))
}

export function GroupSyncAction({connections,label='同步已加入的群',disabled=false}:{connections:BotConnection[];label?:string;disabled?:boolean}){
  const maxImportCount=500
  const client=useQueryClient()
  const [show,setShow]=useState(false)
  const [connectionId,setConnectionId]=useState('')
  const [rulePack,setRulePack]=useState('coc7')
  const [preview,setPreview]=useState<GroupSyncPreview|null>(null)
  const [selected,setSelected]=useState<string[]>([])
  const [result,setResult]=useState<GroupSyncImportResult|null>(null)
  const [search,setSearch]=useState('')
  const enabledConnections=useMemo(()=>connections.filter(connection=>connection.enabled),[connections])
  const activeConnectionId=connectionId||enabledConnections[0]?.id||''
  const activeConnection=enabledConnections.find(connection=>connection.id===activeConnectionId)
  const availableCandidates=preview?.candidates.filter(candidate=>!candidate.already_imported)??[]
  const visibleCandidates=useMemo(()=>{
    const normalized=search.trim().toLocaleLowerCase('zh-CN')
    if(!normalized)return preview?.candidates??[]
    return (preview?.candidates??[]).filter(candidate=>candidate.name.toLocaleLowerCase('zh-CN').includes(normalized)||candidate.external_id.toLocaleLowerCase('zh-CN').includes(normalized))
  },[preview,search])
  const previewSync=useMutation({
    mutationFn:(id:string)=>api<GroupSyncPreview>('/groups/sync/preview',{method:'POST',body:JSON.stringify({connection_id:id})}),
    onSuccess:value=>{setPreview(value);setSelected([]);setResult(null);setSearch('')},
  })
  const importSync=useMutation({
    mutationFn:()=>api<GroupSyncImportResult>('/groups/sync/import',{method:'POST',body:JSON.stringify({connection_id:activeConnectionId,external_ids:selected,rule_pack:rulePack})}),
    onSuccess:value=>{setResult(value);setSelected([]);return refreshCreatedGroups(client)},
  })
  function reset(connection=enabledConnections[0]?.id??''){setConnectionId(connection);setPreview(null);setSelected([]);setResult(null);setSearch('');previewSync.reset();importSync.reset()}
  function open(){reset();setShow(true)}
  function changeConnection(value:string){reset(value)}
  function toggle(externalId:string,checked:boolean){setSelected(current=>checked?(current.includes(externalId)||current.length>=maxImportCount?current:[...current,externalId]):current.filter(id=>id!==externalId))}
  const busy=previewSync.isPending||importSync.isPending
  return <><button className="secondary" title={label} disabled={disabled} onClick={open}><RefreshCw size={16}/>{label}</button>{show&&<Modal title="同步机器人群列表" onClose={()=>setShow(false)}><div className="form-grid sync-groups-form">{enabledConnections.length?<><label className="field"><span>机器人连接</span><select value={activeConnectionId} disabled={busy} onChange={event=>changeConnection(event.target.value)}>{enabledConnections.map(connection=><option value={connection.id} key={connection.id}>{connection.name} · {connection.kind==='qq_official'?'QQ 官方机器人':'QQ账号'}</option>)}</select></label>{activeConnection?.kind==='qq_official'&&<div className="sync-limit"><CircleHelp size={17}/><div><strong>QQ 官方群列表能力有限</strong><span>QQ 官方接口不保证返回完整群列表；同步结果可能只包含机器人已经观察到的群。</span></div></div>}<label className="field"><span>导入群的默认规则</span><select value={rulePack} disabled={busy} onChange={event=>setRulePack(event.target.value)}><option value="coc5">COC 5版</option><option value="coc6">COC 6版</option><option value="coc7">COC 7版</option><option value="generic">通用骰</option></select></label><div className="sync-default-note"><LockKeyhole size={15}/><span>同步后会自动创建“当前跑团”；群聊记录和 AI 权限保持关闭，可在群配置中单独启用。</span></div><button type="button" className="secondary wide" disabled={!activeConnectionId||busy} onClick={()=>previewSync.mutate(activeConnectionId)}><RefreshCw size={15} className={previewSync.isPending?'spin':undefined}/>{previewSync.isPending?'正在读取群列表':'读取可同步群'}</button>{previewSync.error&&<div className="form-error">{previewSync.error.message}</div>}{preview&&!result&&<><div className={cx('sync-capability',preview.capability.mode==='observed_only'&&'limited')}><Radio size={17}/><div><strong>{preview.capability.mode==='live_list'?'实时群列表':'已观察群列表'}</strong><span>{preview.capability.message}</span></div></div><label className="search sync-search"><Search size={16}/><input aria-label="搜索同步候选群" value={search} onChange={event=>setSearch(event.target.value)} placeholder="搜索群名或外部 ID"/></label><div className="sync-select-actions"><span>{selected.length} / {maxImportCount} 个待导入</span><button type="button" className="secondary small" disabled={!availableCandidates.length||busy} onClick={()=>setSelected(availableCandidates.slice(0,maxImportCount).map(candidate=>candidate.external_id))}><Check size={14}/>全选未导入</button><button type="button" className="secondary small" disabled={!selected.length||busy} onClick={()=>setSelected([])}>清空</button></div><div className="sync-candidate-list">{visibleCandidates.length?visibleCandidates.map(candidate=><label className={cx('sync-candidate',candidate.already_imported&&'imported')} key={candidate.external_id}><input type="checkbox" disabled={candidate.already_imported||busy||(!selected.includes(candidate.external_id)&&selected.length>=maxImportCount)} checked={candidate.already_imported||selected.includes(candidate.external_id)} onChange={event=>toggle(candidate.external_id,event.target.checked)}/><div><strong>{candidate.name||candidate.external_id}</strong><span>{candidate.external_id} · {candidate.member_count===null?'成员数未知':candidate.member_count+' 名成员'}</span></div><Badge tone={candidate.already_imported?'neutral':'accent'}>{candidate.already_imported?'已导入':'新群'}</Badge></label>):<div className="sync-empty">{preview.candidates.length?'没有匹配的群':'当前连接没有可同步的群'}</div>}</div>{importSync.error&&<div className="form-error">{importSync.error.message}</div>}</>}{result&&<div className="sync-result"><Check size={20}/><div><strong>同步完成</strong><span>已导入 {result.imported.length} 个群{result.skipped_existing.length?'，跳过 '+result.skipped_existing.length+' 个已存在群':''}{result.skipped_missing.length?'，'+result.skipped_missing.length+' 个群已不可用':''}</span></div></div>}</>:<Empty icon={Bot} title="没有已启用的机器人连接"/>}<div className="modal-actions"><button type="button" className="secondary" onClick={()=>setShow(false)}>{result?'完成':'取消'}</button>{preview&&!result&&<button type="button" className="primary" disabled={!selected.length||busy} onClick={()=>importSync.mutate()}>{importSync.isPending?'正在导入':'导入 '+selected.length+' 个群'}</button>}</div></div></Modal>}</>
}

type ConnectionSetupMode='qq_account'|'qq_official'

function isManagedQqAccount(connection:BotConnection){
  return connection.kind==='one_bot11'&&(connection.config?.connector_mode==='managed_personal_qq'||connection.config?.managed===true)
}

function connectionState(connection:BotConnection):{label:string;tone:'neutral'|'good'|'warn'|'danger'|'accent';dot:string}{
  if(!connection.enabled)return {label:'已停用',tone:'neutral',dot:'offline'}
  if(connection.status==='connected')return {label:'在线',tone:'good',dot:'online'}
  if(['starting','connecting','reconnecting'].includes(connection.status??''))return {label:'启动中',tone:'accent',dot:'waiting'}
  if(['waiting_for_login','waiting_for_account','pending'].includes(connection.status??''))return {label:'等待登录',tone:'warn',dot:'waiting'}
  if(connection.status==='error')return {label:'异常',tone:'danger',dot:'error'}
  return {label:'未连接',tone:'neutral',dot:'offline'}
}

function connectionAccountName(connection:BotConnection){
  return connection.config?.nickname||connection.config?.account_name||connection.name
}

function ConnectionPanel({connections,isPending,error,onAdd,onManage,onEdit}:{connections:BotConnection[];isPending:boolean;error?:Error|null;onAdd:()=>void;onManage:(connection:BotConnection)=>void;onEdit:(connection:BotConnection)=>void}){
  return <section className="panel connection-panel" aria-label="机器人账号">
    <div className="panel-title"><h2>机器人账号</h2><Badge>{connections.length} 个</Badge></div>
    {isPending?<LoadingRows/>:error?<div className="connection-empty"><CircleHelp size={22}/><div><strong>无法读取机器人状态</strong><span>{error.message}</span></div></div>:connections.length?<div className="connection-list">{connections.map(connection=>{
      const state=connectionState(connection)
      const managed=isManagedQqAccount(connection)
      const selfId=connection.config?.self_id
      const syncDisabled=!connection.enabled||(connection.kind==='one_bot11'&&connection.status!=='connected')
      return <article className="connection-row" key={connection.id}>
        <span className={cx('connection-avatar',connection.kind==='qq_official'&&'official')}>{connection.kind==='one_bot11'?<UserRoundCog size={20}/>:<Bot size={20}/>}</span>
        <div className="connection-identity"><div><strong>{connectionAccountName(connection)}</strong><Badge tone={state.tone}><i className={cx('connection-state-dot',state.dot)}/>{state.label}</Badge></div><span>{connection.kind==='one_bot11'?(selfId?`QQ ${selfId}`:'等待自动识别 QQ 账号'):'QQ官方机器人'} · {managed?'由夜骰托管':connection.kind==='one_bot11'?'兼容接入':'开放平台'}</span><small>{connection.last_seen_at?`最近通信 ${fmtTime(connection.last_seen_at)}`:'尚无通信记录'}</small></div>
        <div className="connection-actions">{managed&&<button className="icon-button bordered" title={`管理 QQ 账号：${connection.name}`} aria-label={`管理 QQ 账号：${connection.name}`} onClick={()=>onManage(connection)}><Settings size={16}/></button>}{connection.kind==='qq_official'&&<button className="icon-button bordered" title="更新 QQ 官方凭据" aria-label="更新 QQ 官方凭据" onClick={()=>onEdit(connection)}><Pencil size={16}/></button>}<GroupSyncAction connections={[connection]} label="同步群" disabled={syncDisabled}/></div>
      </article>
    })}</div>:<div className="connection-empty"><MonitorCog size={23}/><div><strong>尚未连接机器人</strong><span>添加 QQ账号或 QQ官方机器人后，可在这里查看在线状态。</span></div><button className="secondary" onClick={onAdd}><Plus size={15}/>连接机器人</button></div>}
  </section>
}

interface ManagedQqAccountSetupProps {
  connection?:BotConnection|null
  runtime?:PersonalQqRuntimeStatus
  isLoading:boolean
  error?:Error|null
  isBusy:boolean
  onStart:(name:string)=>void
  onRetry:()=>void
  onSwitch:()=>void
  onRemove:()=>void
  onClose:()=>void
}

function ManagedQqAccountSetup({connection,runtime,isLoading,error,isBusy,onStart,onRetry,onSwitch,onRemove,onClose}:ManagedQqAccountSetupProps){
  const [riskAcknowledged,setRiskAcknowledged]=useState(false)
  const [connectionName,setConnectionName]=useState('QQ账号')
  const state=connection?connectionState(connection):null
  const selfId=connection?.config?.self_id
  const runtimeReady=runtime?.available===true
  const canAdd=runtimeReady&&(runtime?.can_add??true)
  const dockerManaged=runtime?.deployment==='docker'
  const runtimeLabel=dockerManaged?'Docker QQ 组件':'本机 QQ 组件'
  const qqLoggedInAwaitingOnebot=!!connection&&connection.status!=='connected'&&runtime?.state==='running'
  const waitingForLogin=!!connection&&connection.status!=='connected'&&runtime?.state!=='running'&&(runtime?.state==='login_required'||['waiting_for_login','waiting_for_account','pending'].includes(connection.status??''))
  const showLoginQrcode=waitingForLogin&&runtime?.qrcode_available===true
  const qrcodeUrl=showLoginQrcode&&connection?`/api/v1/connections/${connection.id}/personal-qq/qrcode?t=${encodeURIComponent(String(runtime.qrcode_updated_at??''))}`:undefined
  const capacityKnown=typeof runtime?.capacity==='number'&&typeof runtime?.used==='number'
  const stateTitle=connection?.status==='connected'?'QQ 与夜骰已连接':qqLoggedInAwaitingOnebot?'QQ 已登录，正在连接夜骰':'正在等待 QQ 登录'
  const stateIcon=connection?.status==='connected'?<Check size={24}/>:qqLoggedInAwaitingOnebot?<Network size={24}/>:<QrCode size={24}/>
  const displayState=qqLoggedInAwaitingOnebot?{label:'连接中',tone:'accent' as const}:state
  const stateDescription=qqLoggedInAwaitingOnebot?runtime?.message:selfId?`${connectionAccountName(connection!)} · QQ ${selfId}`:runtime?.message
  const retryLabel=qqLoggedInAwaitingOnebot?'重试 OneBot 连接':'重新启动 QQ 登录'
  return <div className="managed-qq-setup">
    <div className="qq-risk-note"><ShieldAlert size={18}/><div><strong>建议使用专用 QQ 小号</strong><span>QQ账号模式使用第三方兼容组件，可能受到 QQ 更新和账号风控影响。</span></div></div>
    {connection?<div className="managed-account-state"><span className="managed-state-icon">{stateIcon}</span><div><div className="managed-state-title"><strong>{stateTitle}</strong>{displayState&&<Badge tone={displayState.tone}>{displayState.label}</Badge>}</div><span>{stateDescription||'托管组件在线后会自动识别账号，无需填写 QQ 号、Token 或连接地址。'}</span>{qqLoggedInAwaitingOnebot&&selfId&&<small>{connectionAccountName(connection)} · QQ {selfId}</small>}{runtime?.slot&&<small>组件槽位 {runtime.slot}</small>}</div></div>:<div className={cx('managed-account-state',!runtimeReady&&'unavailable')}><span className="managed-state-icon"><MonitorCog size={24}/></span><div><div className="managed-state-title"><strong>{isLoading?'正在检查 QQ 组件':runtimeReady?`${runtimeLabel}已就绪`:`${runtimeLabel}尚未启用`}</strong><Badge tone={canAdd?'good':'neutral'}>{canAdd?'可添加':runtimeReady?'槽位已满':'等待组件'}</Badge></div><span>{error?'无法读取 QQ 组件状态。':runtime?.message||'托管组件可用后，可以在这里添加新的 QQ 账号。'}</span>{runtime?.component_version&&<small>{runtime.component} {runtime.component_version}</small>}</div></div>}
    {!connection&&capacityKnown&&<div className="managed-pool-status" role="status"><UserRoundCog size={17}/><div><strong>QQ 账号槽位</strong><span>已使用 {runtime.used} / {runtime.capacity} 个</span></div></div>}
    {showLoginQrcode&&<div className="managed-login-qrcode"><img key={qrcodeUrl} src={qrcodeUrl} alt="QQ 登录二维码"/><div><strong>使用手机 QQ 扫码登录</strong><span>二维码会自动刷新，登录完成后账号信息将自动同步。</span></div></div>}
    <div className="managed-capabilities"><div><Check size={15}/><span>自动识别登录账号</span></div><div><Check size={15}/><span>支持免 @ 群命令</span></div><div><Check size={15}/><span>登录后可一键同步群</span></div></div>
    {!connection&&canAdd&&<><Field label="连接名称" aria-label="QQ 账号连接名称" value={connectionName} maxLength={80} onChange={event=>setConnectionName(event.target.value)}/><label className="check-row managed-risk-confirm"><input type="checkbox" checked={riskAcknowledged} onChange={event=>setRiskAcknowledged(event.target.checked)}/><span>我了解账号风控风险，并确认使用有权登录的 QQ 账号</span></label></>}
    {error&&<div className="form-error" role="alert">{error.message}</div>}
    <div className="modal-actions managed-account-actions">{connection&&<><button type="button" className="secondary danger-action" disabled={isBusy} onClick={onRemove}><Trash2 size={15}/>删除连接</button><button type="button" className="secondary" disabled={isBusy} onClick={onSwitch}><Repeat2 size={15}/>更换 QQ 账号</button></>}<button type="button" className="secondary" onClick={onClose}>关闭</button>{connection&&connection.status!=='connected'&&<button type="button" className="primary" disabled={!runtimeReady||isBusy} onClick={onRetry}>{isBusy?'正在处理':retryLabel}</button>}{!connection&&<button type="button" className="primary" disabled={!canAdd||!riskAcknowledged||!connectionName.trim()||isBusy} onClick={()=>onStart(connectionName.trim())}>{isBusy?'正在启动':'启动 QQ 登录'}</button>}</div>
  </div>
}

export function GroupsPage({user}:{user:User}){
  const client=useQueryClient()
  const canManage=user.role!=='keeper'
  const [show,setShow]=useState(false)
  const [showConnection,setShowConnection]=useState(false)
  const [editingOfficial,setEditingOfficial]=useState<BotConnection|null>(null)
  const [managedConnectionId,setManagedConnectionId]=useState<string|null>(null)
  const [createdManagedConnection,setCreatedManagedConnection]=useState<BotConnection|null>(null)
  const [connectionMode,setConnectionMode]=useState<ConnectionSetupMode>('qq_account')
  const [search,setSearch]=useState('')
  const groups=useQuery({queryKey:['groups'],queryFn:()=>api<Group[]>('/groups'),refetchInterval:10000})
  const replyProfiles=useQuery({queryKey:['reply-profiles'],queryFn:()=>api<ReplyProfile[]>('/reply-profiles'),enabled:canManage,retry:false})
  const connections=useQuery({queryKey:['connections'],queryFn:()=>api<BotConnection[]>('/connections'),enabled:canManage,refetchInterval:showConnection?3000:10000})
  const managedConnection=(connections.data??[]).find(connection=>connection.id===managedConnectionId)??(createdManagedConnection?.id===managedConnectionId?createdManagedConnection:null)
  const personalQqRuntime=useQuery({queryKey:['personal-qq-runtime',managedConnectionId??'pool'],queryFn:()=>api<PersonalQqRuntimeStatus>(managedConnectionId?`/connections/${managedConnectionId}/personal-qq/status`:'/connections/personal-qq/status'),enabled:canManage&&showConnection&&connectionMode==='qq_account',refetchInterval:3000,retry:false})
  const create=useMutation({mutationFn:(value:object)=>api('/groups',{method:'POST',body:JSON.stringify(value)}),onSuccess:()=>{setShow(false);return refreshCreatedGroups(client)}})
  const updateSettings=useMutation({mutationFn:({id,value}:{id:string;value:object})=>api(`/groups/${id}/settings`,{method:'POST',body:JSON.stringify(value)}),onSuccess:()=>{client.invalidateQueries({queryKey:['groups']});client.invalidateQueries({queryKey:['dashboard']})}})
  const createConnection=useMutation({mutationFn:(value:Record<string,unknown>)=>api<BotConnection>('/connections',{method:'POST',body:JSON.stringify(value)}),onSuccess:(created,variables)=>{if(variables.kind==='qq_official'){setShowConnection(false)}else{setCreatedManagedConnection(created);client.setQueryData<BotConnection[]>(['connections'],current=>current?.some(connection=>connection.id===created.id)?current:[...(current??[]),created]);setManagedConnectionId(created.id)}client.invalidateQueries({queryKey:['connections']});client.invalidateQueries({queryKey:['personal-qq-runtime','pool']});client.invalidateQueries({queryKey:['dashboard']})}})
  const updateConnection=useMutation({mutationFn:({id,value}:{id:string;value:Record<string,unknown>})=>api('/connections/'+id+'/credentials',{method:'POST',body:JSON.stringify(value)}),onSuccess:()=>{setShowConnection(false);setEditingOfficial(null);client.invalidateQueries({queryKey:['connections']});client.invalidateQueries({queryKey:['dashboard']})}})
  const retryPersonalQq=useMutation({mutationFn:(id:string)=>api(`/connections/${id}/personal-qq/status`,{method:'POST',body:JSON.stringify({risk_acknowledged:true})}),onSuccess:(_value,id)=>{client.invalidateQueries({queryKey:['personal-qq-runtime',id]});client.invalidateQueries({queryKey:['connections']})}})
  const switchPersonalQq=useMutation({mutationFn:(id:string)=>api(`/connections/${id}/personal-qq/switch`,{method:'POST',body:JSON.stringify({risk_acknowledged:true})}),onSuccess:(_value,id)=>{client.invalidateQueries({queryKey:['personal-qq-runtime',id]});client.invalidateQueries({queryKey:['connections']})}})
  const deleteConnection=useMutation({mutationFn:(id:string)=>api(`/connections/${id}`,{method:'DELETE'}),onSuccess:()=>{setShowConnection(false);setManagedConnectionId(null);setCreatedManagedConnection(null);client.invalidateQueries({queryKey:['connections']});client.invalidateQueries({queryKey:['personal-qq-runtime','pool']});client.invalidateQueries({queryKey:['groups']});client.invalidateQueries({queryKey:['dashboard']})}})
  const visibleGroups=(groups.data??[]).filter(group=>`${group.name} ${group.external_id}`.toLowerCase().includes(search.trim().toLowerCase()))
  function submit(event:FormEvent<HTMLFormElement>){event.preventDefault();const data=new FormData(event.currentTarget);create.mutate({name:data.get('name'),external_id:data.get('external_id'),transport_kind:data.get('transport_kind'),rule_pack:data.get('rule_pack'),preferred_bot_id:data.get('preferred_bot_id')||null,reply_profile_id:data.get('reply_profile_id')||null,bot_enabled:true,recording_enabled:data.get('recording_enabled')==='on',ai_enabled:data.get('ai_enabled')==='on'})}
  function submitOfficialConnection(event:FormEvent<HTMLFormElement>){event.preventDefault();const data=new FormData(event.currentTarget);const credentials={app_id:data.get('app_id'),client_secret:data.get('client_secret'),sandbox:data.get('sandbox')==='on'};if(editingOfficial){updateConnection.mutate({id:editingOfficial.id,value:credentials})}else{createConnection.mutate({name:data.get('name'),kind:'qq_official',credentials,capabilities:{receives_all_group_messages:data.get('receives_all')==='on'},config:{}})}}
  function startManagedQq(name:string){createConnection.mutate({name,kind:'one_bot11',credentials:{},capabilities:{},config:{managed:true,risk_acknowledged:true}})}
  function openConnectionSetup(){setEditingOfficial(null);setManagedConnectionId(null);setCreatedManagedConnection(null);setConnectionMode('qq_account');resetConnectionMutations();setShowConnection(true)}
  function openManagedAccount(connection:BotConnection){setEditingOfficial(null);setManagedConnectionId(connection.id);setCreatedManagedConnection(null);setConnectionMode('qq_account');resetConnectionMutations();setShowConnection(true)}
  function openOfficialUpdate(connection:BotConnection){setEditingOfficial(connection);setManagedConnectionId(null);setCreatedManagedConnection(null);setConnectionMode('qq_official');resetConnectionMutations();setShowConnection(true)}
  function closeConnectionSetup(){setShowConnection(false);setEditingOfficial(null);setManagedConnectionId(null);setCreatedManagedConnection(null);resetConnectionMutations()}
  function chooseConnectionMode(mode:ConnectionSetupMode){setEditingOfficial(null);setManagedConnectionId(null);setCreatedManagedConnection(null);setConnectionMode(mode);resetConnectionMutations()}
  function resetConnectionMutations(){createConnection.reset();updateConnection.reset();retryPersonalQq.reset();switchPersonalQq.reset();deleteConnection.reset()}
  function switchManagedAccount(){if(managedConnection&&window.confirm(`确认更换「${connectionAccountName(managedConnection)}」当前登录的 QQ 账号？原账号会退出，并重新显示登录二维码。`))switchPersonalQq.mutate(managedConnection.id)}
  function removeManagedConnection(){if(managedConnection&&window.confirm(`确认删除机器人连接「${connectionAccountName(managedConnection)}」？已同步的群配置会保留，但不再使用这个账号收发消息。`))deleteConnection.mutate(managedConnection.id)}
  return <>
    <PageHeader title="群与机器人" meta="管理 QQ账号、QQ官方机器人和已同步群" actions={canManage?<><GroupSyncAction connections={connections.data??[]}/><button className="secondary" onClick={()=>setShow(true)}><Plus size={16}/>添加群</button><button className="primary" onClick={openConnectionSetup}><UserRoundCog size={16}/>添加机器人</button></>:undefined}/>
    {canManage&&<ConnectionPanel connections={connections.data??[]} isPending={connections.isPending} error={connections.error} onAdd={openConnectionSetup} onManage={openManagedAccount} onEdit={openOfficialUpdate}/>}
    <div className="panel table-panel groups-table">
      <div className="table-toolbar"><label className="search"><Search size={16}/><input aria-label="搜索群" value={search} onChange={event=>setSearch(event.target.value)} placeholder="搜索群名或外部 ID"/></label><Badge>{groups.data?.length??0} 个群</Badge></div>
      {groups.isPending?<LoadingRows/>:groups.data?.length?<div className="data-table">
        <div className="table-head"><span>群</span><span>响应</span><span>规则</span><span>记录</span><span>AI</span><span>当前跑团</span></div>
        {visibleGroups.map(group=><div className={cx('table-row',!group.bot_enabled&&'group-disabled')} key={group.id}>
          <div className="primary-cell"><span className="row-icon"><Users size={17}/></span><div><strong>{group.name}</strong><span>{group.external_id}</span>{group.requires_bot_mention&&<span className="mention-required">QQ 官方命令需 @</span>}{canManage&&replyProfiles.data?.length&&<label className="group-profile-inline"><span>身份模板</span><select aria-label={`${group.name}身份模板`} value={group.reply_profile_id??''} onChange={event=>updateSettings.mutate({id:group.id,value:event.target.value?{reply_profile_id:event.target.value}:{clear_reply_profile:true}})} disabled={updateSettings.isPending}>{replyProfiles.data.map(profile=><option value={profile.id} key={profile.id}>{profile.name}{profile.is_default?'（默认）':''}</option>)}</select></label>}</div></div>
          <span className="group-table-cell" data-label="响应"><label className="switch-control" title={group.bot_enabled?'机器人正在响应':'机器人已停止响应'}><input aria-label={`${group.name}机器人响应`} type="checkbox" checked={group.bot_enabled} disabled={updateSettings.isPending} onChange={event=>updateSettings.mutate({id:group.id,value:{bot_enabled:event.target.checked}})}/><span className="switch-track"><Power size={11}/></span></label></span>
          <span className="group-table-cell" data-label="规则"><Badge tone="accent">{group.rule_pack.toUpperCase()}</Badge></span>
          <span className="group-table-cell" data-label="记录"><label className="switch-control" title={group.recording_enabled?'正在记录普通群消息':'普通群消息不会保存'}><input aria-label={`${group.name}群消息记录`} type="checkbox" checked={group.recording_enabled} disabled={updateSettings.isPending} onChange={event=>updateSettings.mutate({id:group.id,value:{recording_enabled:event.target.checked}})}/><span className="switch-track"><Radio size={11}/></span></label></span>
          <span className="group-table-cell" data-label="AI">
            {canManage?<label className="switch-control" title="允许 KP 按需发送上下文给 AI">
              <input aria-label={`${group.name}允许使用 AI`} type="checkbox" checked={group.ai_enabled} disabled={updateSettings.isPending} onChange={event=>{
                const enabled=event.target.checked
                if(enabled&&!window.confirm(`允许「${group.name}」的 KP 在使用副驾时将近期群消息、人物卡、线索与资料发送给配置的 AI 服务？请先取得参与者同意。`))return
                updateSettings.mutate({id:group.id,value:{ai_enabled:enabled}})
              }}/>
              <span className="switch-track"><Sparkles size={11}/></span>
            </label>:<Badge tone={group.ai_enabled?'good':'neutral'}>{group.ai_enabled?'启用':'关闭'}</Badge>}
          </span>
          <span className="group-table-cell group-campaign-cell" data-label="当前跑团">{group.active_campaign_id?<Link to={'/campaigns/'+group.active_campaign_id}>{group.active_campaign_name}<ChevronRight size={14}/></Link>:<span className="muted">无</span>}</span>
        </div>)}
      </div>:<Empty icon={Network} title="还没有群配置" action={canManage?<button className="secondary" onClick={()=>setShow(true)}><Plus size={15}/>添加群</button>:undefined}/>}
    </div>
    {!groups.isPending&&!!groups.data?.length&&!visibleGroups.length&&<Empty icon={Search} title="没有匹配的群"/>}
    {updateSettings.error&&<div className="form-error page-error">{updateSettings.error.message}</div>}
    {canManage&&show&&<Modal title="添加 QQ 群" onClose={()=>setShow(false)}><form onSubmit={submit} className="form-grid"><Field label="群名称" name="name" required/><Field label="群 OpenID / 群号" name="external_id" required/><Select label="接入通道" name="transport_kind" options={[['one_bot11','QQ账号'],['qq_official','QQ官方机器人']]}/><Select label="默认规则" name="rule_pack" options={[['coc5','COC 5版'],['coc6','COC 6版'],['coc7','COC 7版'],['generic','通用骰']]}/><Select label="首选机器人" name="preferred_bot_id" options={[['','自动故障转移'],...(connections.data??[]).map(connection=>[connection.id,connection.name] as [string,string])]}/>{replyProfiles.data?.length&&<Select label="身份模板" name="reply_profile_id" options={replyProfiles.data.map(profile=>[profile.id,profile.name+(profile.is_default?'（默认）':'')] as [string,string])}/>}<label className="check-row"><input type="checkbox" name="recording_enabled"/><span>记录非命令群消息</span></label><label className="check-row"><input type="checkbox" name="ai_enabled"/><span>允许 KP 按需发送上下文给 AI</span></label><div className="sync-default-note"><LockKeyhole size={15}/><span>保存后会自动创建一个进行中的“当前跑团”，命令可直接开始使用。</span></div><div className="modal-actions"><button type="button" className="secondary" onClick={()=>setShow(false)}>取消</button><button className="primary" disabled={create.isPending}>保存</button></div></form></Modal>}
    {canManage&&showConnection&&<Modal title={editingOfficial?'更新 QQ官方机器人':managedConnection?'管理 QQ账号':'添加机器人'} onClose={closeConnectionSetup}><div className="connection-setup"><div className="connection-mode-tabs" role="tablist" aria-label="机器人接入方式"><button type="button" role="tab" aria-selected={connectionMode==='qq_account'} className={cx(connectionMode==='qq_account'&&'active')} onClick={()=>chooseConnectionMode('qq_account')} disabled={!!editingOfficial||!!managedConnection}><UserRoundCog size={17}/><span>QQ账号</span></button><button type="button" role="tab" aria-selected={connectionMode==='qq_official'} className={cx(connectionMode==='qq_official'&&'active')} onClick={()=>chooseConnectionMode('qq_official')} disabled={!!managedConnection}><Bot size={17}/><span>QQ官方机器人</span></button></div>{connectionMode==='qq_account'?<ManagedQqAccountSetup connection={managedConnection} runtime={personalQqRuntime.data} isLoading={personalQqRuntime.isPending} error={personalQqRuntime.error??createConnection.error??retryPersonalQq.error??switchPersonalQq.error??deleteConnection.error} isBusy={createConnection.isPending||retryPersonalQq.isPending||switchPersonalQq.isPending||deleteConnection.isPending} onStart={startManagedQq} onRetry={()=>managedConnection&&retryPersonalQq.mutate(managedConnection.id)} onSwitch={switchManagedAccount} onRemove={removeManagedConnection} onClose={closeConnectionSetup}/>:<form onSubmit={submitOfficialConnection} className="form-grid official-connection-form"><div className="official-intro"><Bot size={19}/><div><strong>{editingOfficial?'重新填写 QQ 官方凭据':'QQ 开放平台连接'}</strong><span>{editingOfficial?'主密钥已轮换，请从 QQ 开放平台重新填写 AppID 和 ClientSecret。':'保存后由夜骰连接官方 Gateway；主动发言能力取决于开放平台权限。'}</span></div></div><Field label="连接名称" name="name" required defaultValue={editingOfficial?.name??''} readOnly={!!editingOfficial}/><Field label="QQ AppID" name="app_id" required/><Field label="ClientSecret" name="client_secret" type="password" required autoComplete="new-password"/>{!editingOfficial&&<label className="check-row"><input type="checkbox" name="receives_all"/><span>已申请全量群消息权限</span></label>}<label className="check-row"><input type="checkbox" name="sandbox"/><span>使用 QQ 官方沙箱</span></label>{(createConnection.error||updateConnection.error)&&<div className="form-error" role="alert">{(createConnection.error||updateConnection.error)?.message}</div>}<div className="modal-actions"><button type="button" className="secondary" onClick={closeConnectionSetup}>取消</button><button className="primary" disabled={createConnection.isPending||updateConnection.isPending}>{createConnection.isPending||updateConnection.isPending?(editingOfficial?'正在更新':'正在保存'):(editingOfficial?'更新并重新连接':'加密保存')}</button></div></form>}</div></Modal>}
  </>
}
function Select({label,name,options,defaultValue}:{label:string;name:string;options:Array<[string,string]>;defaultValue?:string}){return <label className="field"><span>{label}</span><select name={name} defaultValue={defaultValue}>{options.map(([v,l])=><option value={v} key={v}>{l}</option>)}</select></label>}

export function CampaignsPage(){
  const client=useQueryClient()
  const nav=useNavigate()
  const [show,setShow]=useState(false)
  const [search,setSearch]=useState('')
  const campaigns=useQuery({queryKey:['campaigns'],queryFn:()=>api<Campaign[]>('/campaigns')})
  const groups=useQuery({queryKey:['groups'],queryFn:()=>api<Group[]>('/groups')})
  const replyProfiles=useQuery({queryKey:['reply-profiles'],queryFn:()=>api<ReplyProfile[]>('/reply-profiles'),retry:false})
  const create=useMutation({
    mutationFn:(value:object)=>api<Campaign>('/campaigns',{method:'POST',body:JSON.stringify(value)}),
    onSuccess:campaign=>{
      client.invalidateQueries({queryKey:['campaigns']})
      client.invalidateQueries({queryKey:['groups']})
      nav(`/campaigns/${campaign.id}`)
    },
  })
  const remove=useMutation({
    mutationFn:(id:string)=>api<void>(`/campaigns/${id}`,{method:'DELETE'}),
    onSuccess:()=>{
      client.invalidateQueries({queryKey:['campaigns']})
      client.invalidateQueries({queryKey:['groups']})
      client.invalidateQueries({queryKey:['dashboard']})
    },
  })
  const visibleCampaigns=useMemo(()=>{
    const normalized=search.trim().toLocaleLowerCase('zh-CN')
    if(!normalized)return campaigns.data??[]
    return (campaigns.data??[]).filter(campaign=>[
      campaign.name,
      campaign.group_name,
      campaign.group_external_id,
    ].some(value=>value?.toLocaleLowerCase('zh-CN').includes(normalized)))
  },[campaigns.data,search])
  function submit(event:FormEvent<HTMLFormElement>){
    event.preventDefault()
    const data=new FormData(event.currentTarget)
    create.mutate({
      group_id:data.get('group_id'),
      name:data.get('name'),
      rule_pack:data.get('rule_pack'),
      secret_mode:data.get('secret_mode')==='on',
      recording_enabled:data.get('recording_enabled')==='on',
      reply_profile_id:data.get('reply_profile_id')||null,
      activate:true,
    })
  }
  function deleteCampaign(campaign:Campaign){
    if(remove.isPending||!window.confirm(`确认删除跑团「${campaign.name}」？团聊、人物卡、线索和数值轨迹都会一并删除。`))return
    remove.mutate(campaign.id)
  }
  return <>
    <PageHeader title="跑团" meta="每个群同时只路由一个进行中的团" actions={<button className="primary" disabled={!groups.data?.length} onClick={()=>setShow(true)}><Plus size={16}/>新建跑团</button>}/>
    <div className="campaign-list-toolbar"><label className="search"><Search size={16}/><input aria-label="搜索跑团" value={search} onChange={event=>setSearch(event.target.value)} placeholder="搜索跑团名、群名或群号"/></label><Badge>{visibleCampaigns.length} 个跑团</Badge></div>
    <div className="campaign-grid">{campaigns.isPending?<LoadingRows/>:visibleCampaigns.map(c=><article className="campaign-tile" key={c.id}><div className="tile-top"><span className="campaign-symbol large"><Dices size={22}/></span><div className="tile-actions"><Badge tone={c.status==='active'?'good':'neutral'}>{c.status==='active'?'进行中':c.status==='planned'?'计划中':'已归档'}</Badge><button className="icon-button danger-icon" title={`删除跑团：${c.name}`} aria-label={`删除跑团：${c.name}`} disabled={remove.isPending} onClick={()=>deleteCampaign(c)}><Trash2 size={16}/></button></div></div><Link to={`/campaigns/${c.id}`} className="campaign-tile-main"><h2>{c.name}</h2><div className="tile-meta"><span>{c.rule_pack.toUpperCase()}</span><span>{c.group_name} · {c.group_external_id}</span><span>{fmtTime(c.started_at)}</span>{c.secret_mode&&<span><LockKeyhole size={13}/>秘密团</span>}</div><span className="tile-open">进入工作台<ChevronRight size={16}/></span></Link></article>)}</div>
    {!campaigns.isPending&&!campaigns.data?.length&&<Empty icon={NotebookTabs} title="暂无跑团记录"/>}
    {!campaigns.isPending&&!!campaigns.data?.length&&!visibleCampaigns.length&&<Empty icon={Search} title="没有匹配的跑团"/>}
    {remove.error&&<div className="form-error page-error">删除跑团失败：{remove.error.message}</div>}
    {show&&<Modal title="新建跑团" onClose={()=>setShow(false)}><form onSubmit={submit} className="form-grid"><Field label="跑团名称" name="name" required/><Select label="QQ群" name="group_id" options={(groups.data??[]).map(g=>[g.id,g.name])}/><Select label="规则包" name="rule_pack" options={[['coc5','COC 5版'],['coc6','COC 6版'],['coc7','COC 7版'],['generic','通用骰']]}/>{replyProfiles.data?.length&&<Select label="身份模板（可选）" name="reply_profile_id" options={[["","跟随群默认"],...replyProfiles.data.map(profile=>[profile.id,profile.name+(profile.is_default?'（默认）':'')] as [string,string])]}/>}<label className="check-row"><input type="checkbox" name="recording_enabled" defaultChecked/><span>开始记录群消息</span></label><label className="check-row"><input type="checkbox" name="secret_mode"/><span>启用秘密团模式</span></label>{create.error&&<div className="form-error">{create.error.message}</div>}<div className="modal-actions"><button type="button" className="secondary" onClick={()=>setShow(false)}>取消</button><button className="primary" disabled={create.isPending}>创建并开始</button></div></form></Modal>}
  </>
}

type DeskTab='feed'|'characters'|'clues'|'ai'
function CampaignDesk(){
  const {id=''}=useParams()
  const [tab,setTab]=useState<DeskTab>('feed')
  const campaigns=useQuery({queryKey:['campaigns'],queryFn:()=>api<Campaign[]>('/campaigns')})
  const groups=useQuery({queryKey:['groups'],queryFn:()=>api<Group[]>('/groups'),refetchInterval:10000})
  const campaign=campaigns.data?.find(c=>c.id===id)
  const group=groups.data?.find(value=>value.id===campaign?.group_id)
  const characters=useQuery({queryKey:['characters',id],queryFn:()=>api<Character[]>(`/campaigns/${id}/characters`),enabled:!!id})
  const messages=useQuery({queryKey:['messages',id],queryFn:()=>api<ChatMessage[]>(`/campaigns/${id}/messages?limit=150`),enabled:!!id,refetchInterval:5000})
  const valueHistory=useQuery({queryKey:['value-history',id],queryFn:()=>api<ValueHistory[]>(`/campaigns/${id}/value-history`),enabled:!!id,refetchInterval:10000})
  const hiddenRolls=useQuery({queryKey:['hidden-rolls',id],queryFn:()=>api<HiddenRollLog[]>(`/campaigns/${id}/hidden-rolls?limit=100`),enabled:!!id,refetchInterval:5000})
  const suggestions=useQuery({queryKey:['suggestions',id],queryFn:()=>api<Suggestion[]>(`/suggestions?campaign_id=${id}`),enabled:!!id})
  useEffect(()=>{const protocol=location.protocol==='https:'?'wss':'ws';const ws=new WebSocket(`${protocol}://${location.host}/api/v1/events`);ws.onmessage=()=>{messages.refetch();suggestions.refetch();valueHistory.refetch();hiddenRolls.refetch()};return()=>ws.close()},[id])
  return <><PageHeader title={campaign?.name??'跑团工作台'} meta={`${campaign?.rule_pack.toUpperCase()??''} · ${campaign?.secret_mode?'秘密团':'公开团'}`} actions={<a className="secondary button-link" href={`/api/v1/campaigns/${id}/export`}><Download size={16}/>导出</a>}/><div className="desk-tabs">{([['feed','团聊',MessageSquareText],['characters','人物卡',Users],['clues','线索与 NPC',ClipboardList],['ai','KP 副驾',Sparkles]] as const).map(([value,label,Icon])=><button className={cx(tab===value&&'active')} onClick={()=>setTab(value)} key={value}><Icon size={16}/>{label}{value==='ai'&&(suggestions.data?.filter(s=>s.status==='pending').length??0)>0&&<i>{suggestions.data?.filter(s=>s.status==='pending').length}</i>}</button>)}</div>{tab==='feed'&&<FeedPane campaignId={id} campaignActive={campaign?.status==='active'} group={group} messages={messages.data??[]} valueHistory={valueHistory.data??[]} valueHistoryLoading={valueHistory.isPending} valueHistoryError={valueHistory.error} onValueHistoryRetry={()=>valueHistory.refetch()} hiddenRolls={hiddenRolls.data??[]} hiddenRollsLoading={hiddenRolls.isPending} hiddenRollsError={hiddenRolls.error} onHiddenRollsRetry={()=>hiddenRolls.refetch()}/>} {tab==='characters'&&<CharacterPane campaignId={id} rulePack={campaign?.rule_pack??'coc7'} characters={characters.data??[]}/>} {tab==='clues'&&<CluePane campaignId={id}/>} {tab==='ai'&&<AiDesk campaignId={id} suggestions={suggestions.data??[]}/>}</>
}

const valueFieldLabels:Record<string,string>={
  hp:'生命值 (HP)',san:'理智 (SAN)',mp:'魔法值 (MP)',str:'力量',con:'体质',siz:'体型',dex:'敏捷',app:'外貌',
  int:'智力 / 灵感',pow:'意志',edu:'教育',luck:'幸运',credit:'信誉',credit_rating:'信誉',dodge:'闪避',
  mythos:'克苏鲁神话',cthulhu_mythos:'克苏鲁神话',mov:'移动力',move:'移动力',db:'伤害加值',build:'体格',
  native_language:'母语',interest_points:'兴趣点',age:'年龄',idea:'灵感',appearance:'外貌',education:'教育',
}
const nonValueHistoryActions=new Set(['character.exported','character.locked','character.renamed','character.selected','character.unlocked'])

type ValueHistoryChange={field:string;before:unknown;after:unknown}
function objectValue(value:unknown):Record<string,unknown>|undefined{
  return value!==null&&typeof value==='object'&&!Array.isArray(value)?value as Record<string,unknown>:undefined
}
function valueHistoryFields(value:unknown,side:'before'|'after',action:string):Record<string,unknown>{
  const record=objectValue(value)
  if(!record)return {}
  const values=objectValue(record.values)
  if(values)return values
  if(typeof record.field==='string'){
    const key=side==='before'?'old':'new'
    return Object.prototype.hasOwnProperty.call(record,key)?{[record.field]:record[key]}:{}
  }
  if(nonValueHistoryActions.has(action))return {}
  const metadata=new Set(['id','campaign_id','owner_identity_id','revision','created_at','updated_at','name','locked','current','field','old','new','suggestion_id'])
  return Object.fromEntries(Object.entries(record).filter(([key])=>!metadata.has(key)))
}
function historyChanges(event:ValueHistory):ValueHistoryChange[]{
  const before=valueHistoryFields(event.before_value,'before',event.action)
  const after=valueHistoryFields(event.after_value,'after',event.action)
  return [...new Set([...Object.keys(before),...Object.keys(after)])]
    .filter(field=>!Object.is(before[field],after[field]))
    .map(field=>({field,before:before[field],after:after[field]}))
}
function valueFieldLabel(field:string){return valueFieldLabels[field.toLocaleLowerCase('zh-CN')]??field}
function historyValue(value:unknown){
  if(value===undefined)return '未设置'
  if(value===null)return '空'
  if(typeof value==='boolean')return value?'是':'否'
  if(typeof value==='number')return value.toLocaleString('zh-CN')
  return typeof value==='string'?value:JSON.stringify(value)
}
function historyActionLabel(action:string){
  const labels:Record<string,string>={
    'character.created':'创建人物卡','character.updated':'网页编辑','character.attributes.updated':'属性更新',
    'character.attributes.deleted':'删除属性','character.cleared':'清空属性','character.san.apply':'SAN 检定',
    'character.growth.apply':'成长检定','character.ai_suggestion.applied':'确认 AI 建议','character.ai_suggestion.reverted':'撤销 AI 建议',
  }
  return labels[action]??action
}
function historySource(event:ValueHistory){
  if(event.source==='ai'||event.action.includes('.ai_suggestion.'))return event.actor?.display_name?`AI 建议 · ${event.actor.display_name}`:'AI 建议'
  if(event.source==='qq'||event.actor?.kind==='qq_identity')return event.actor?.display_name?`QQ 群命令 · ${event.actor.display_name}`:'QQ 群命令'
  if(event.actor?.display_name)return `网页 · ${event.actor.display_name}`
  return event.source==='web'?'网页':'QQ 群命令'
}

type FeedPaneProps={
  campaignId:string
  campaignActive:boolean
  group?:Group
  messages:ChatMessage[]
  valueHistory?:ValueHistory[]
  valueHistoryLoading?:boolean
  valueHistoryError?:Error|null
  onValueHistoryRetry?:()=>void
  hiddenRolls?:HiddenRollLog[]
  hiddenRollsLoading?:boolean
  hiddenRollsError?:Error|null
  onHiddenRollsRetry?:()=>void
}
export function FeedPane({campaignId,campaignActive,group,messages,valueHistory=[],valueHistoryLoading=false,valueHistoryError=null,onValueHistoryRetry,hiddenRolls=[],hiddenRollsLoading=false,hiddenRollsError=null,onHiddenRollsRetry}:FeedPaneProps){
  const client=useQueryClient()
  const [content,setContent]=useState('')
  const [activityTab,setActivityTab]=useState<'values'|'hidden-rolls'>('values')
  const chatListRef=useRef<HTMLDivElement>(null)
  const followLatestMessage=useRef(true)
  const previousCampaignId=useRef(campaignId)
  const updateRecording=useMutation({
    mutationFn:(enabled:boolean)=>api<Group>(`/groups/${group?.id}/settings`,{method:'POST',body:JSON.stringify({recording_enabled:enabled})}),
    onSuccess:()=>{client.invalidateQueries({queryKey:['groups']});client.invalidateQueries({queryKey:['dashboard']})},
  })
  const send=useMutation({
    mutationFn:(value:string)=>api<{sent:boolean;recorded:boolean;connection_name:string}>(`/campaigns/${campaignId}/messages`,{method:'POST',body:JSON.stringify({content:value})}),
    onSuccess:()=>{setContent('');client.invalidateQueries({queryKey:['messages',campaignId]})},
  })
  function submit(event:FormEvent<HTMLFormElement>){event.preventDefault();if(group&&campaignActive&&content.trim())send.mutate(content)}
  function updateMessageFollowState(event:React.UIEvent<HTMLDivElement>){
    const list=event.currentTarget
    followLatestMessage.current=list.scrollHeight-list.scrollTop-list.clientHeight<=48
  }
  useLayoutEffect(()=>{
    if(previousCampaignId.current!==campaignId){
      previousCampaignId.current=campaignId
      followLatestMessage.current=true
    }
    const list=chatListRef.current
    if(list&&followLatestMessage.current)list.scrollTop=list.scrollHeight
  },[campaignId,messages])
  const recording=group?.recording_enabled??false
  const visibleHistory=valueHistory.map(event=>({event,changes:historyChanges(event)})).filter(item=>item.changes.length>0)
  return <div className="feed-layout">
    <section className="panel chat-panel">
      <div className="panel-title"><h2>团聊记录</h2><div className="feed-status">{group?<Badge tone={group.requires_bot_mention?'warn':'good'}>{group.requires_bot_mention?'命令需 @':'支持免 @ 命令'}</Badge>:<Badge>读取群状态</Badge>}<label className="switch-control recording-control" title={recording?'正在记录普通群消息':'普通群消息不会保存'}><span>{recording?'记录中':'记录关闭'}</span><input aria-label="记录群消息" type="checkbox" checked={recording} disabled={!group||updateRecording.isPending} onChange={event=>updateRecording.mutate(event.target.checked)}/><span className="switch-track"><Radio size={11}/></span></label></div></div>
      <div className="chat-list" ref={chatListRef} role="log" aria-label="团聊记录列表" aria-live="polite" onScroll={updateMessageFollowState}>{messages.length?messages.map(m=><article className={cx('chat-line',m.is_command&&'command')} key={m.id}><div className="avatar small-avatar">{m.sender_name.slice(0,1)}</div><div><header><strong>{m.sender_name}</strong><time>{fmtTime(m.occurred_at)}</time>{m.is_command&&<Badge tone="accent">指令</Badge>}</header><p className="chat-content"><CqMessage content={m.content} media={m.media} campaignId={campaignId} messageId={m.id}/></p></div></article>):<Empty icon={MessageSquareText} title={recording?'等待群消息':'群消息记录已关闭'}/>}</div>
      <form className="bot-compose" onSubmit={submit}><textarea aria-label="机器人发言内容" value={content} disabled={!group||!campaignActive} onChange={event=>{setContent(event.target.value);send.reset()}} maxLength={2000} placeholder={campaignActive?'以机器人身份发送到当前 QQ 群':'仅进行中的跑团可发送'}/><button className="primary icon-only" title="发送到 QQ 群" disabled={!group||!campaignActive||!content.trim()||send.isPending}>{send.isPending?<RefreshCw className="spin" size={18}/>:<Send size={18}/>}</button></form>
      {!campaignActive&&<div className="bot-send-status bot-send-unavailable">仅进行中的跑团可发送</div>}{send.data&&<div className="bot-send-status">已通过 {send.data.connection_name} 发送{send.data.recorded?'并写入团聊记录':'；当前记录关闭'}</div>}{send.error&&<div className="form-error bot-send-error">{send.error.message}</div>}{updateRecording.error&&<div className="form-error bot-send-error">{updateRecording.error.message}</div>}
    </section>
    <aside className="panel activity-panel">
      <div className="activity-tabs" role="tablist" aria-label="团务记录类型">
        <button role="tab" aria-selected={activityTab==='values'} className={cx(activityTab==='values'&&'active')} onClick={()=>setActivityTab('values')}><Gauge size={14}/>数值轨迹<span>{visibleHistory.length}</span></button>
        <button role="tab" aria-selected={activityTab==='hidden-rolls'} className={cx(activityTab==='hidden-rolls'&&'active')} onClick={()=>setActivityTab('hidden-rolls')}><LockKeyhole size={14}/>暗骰记录<span>{hiddenRolls.length}</span></button>
      </div>
      {activityTab==='values'?(valueHistoryLoading?<div className="value-history-loading" aria-label="正在读取数值轨迹"><LoadingRows/></div>:valueHistoryError?<Empty icon={Gauge} title="数值轨迹加载失败" action={onValueHistoryRetry&&<button className="secondary small" onClick={onValueHistoryRetry}><RefreshCw size={14}/>重试</button>}/>:visibleHistory.length?<div className="value-history-list" aria-label="数值轨迹列表">{visibleHistory.map(({event,changes})=><article className="value-history-event" key={event.id}><header><div><strong>{event.character_name}</strong><span title={event.action}>{historyActionLabel(event.action)}</span></div><time>{fmtTime(event.occurred_at)}</time></header><div className="value-history-changes">{changes.map(change=><div className="value-history-change" key={change.field}><span>{valueFieldLabel(change.field)}</span><div><s>{historyValue(change.before)}</s><ChevronRight size={13}/><strong>{historyValue(change.after)}</strong></div></div>)}</div><footer>{historySource(event)}</footer></article>)}</div>:<Empty icon={Gauge} title="暂无状态变化"/>):(hiddenRollsLoading?<div className="value-history-loading" aria-label="正在读取暗骰记录"><LoadingRows/></div>:hiddenRollsError?<Empty icon={LockKeyhole} title="暗骰记录加载失败" action={onHiddenRollsRetry&&<button className="secondary small" onClick={onHiddenRollsRetry}><RefreshCw size={14}/>重试</button>}/>:hiddenRolls.length?<div className="hidden-roll-list" aria-label="暗骰记录列表">{hiddenRolls.map(roll=><article className="hidden-roll-event" key={roll.id}><header><div><strong>{roll.actor_name}</strong><span>{roll.expression}{roll.result.reason?` · ${roll.result.reason}`:''}</span></div><time>{fmtTime(roll.created_at)}</time></header><div className="hidden-roll-value"><Dices size={17}/><strong>{typeof roll.result.value==='number'?roll.result.value:'结果已记录'}</strong></div>{roll.result.terms?.length?<div className="hidden-roll-terms">{roll.result.terms.map((term,index)=><span key={`${term.notation}-${index}`}>{term.notation}=[{term.results.join(', ')}]</span>)}</div>:null}<footer><LockKeyhole size={11}/>仅 KP · {roll.algorithm}</footer></article>)}</div>:<Empty icon={LockKeyhole} title="暂无暗骰记录"/>)}
    </aside>
  </div>
}
type CharacterValueRow={id:number;key:string;value:string}
let nextCharacterValueRowId=0

const caseInsensitiveCharacterFields=new Set([
  'str','con','siz','dex','app','int','pow','edu','luck','age','san','hp','mp',
  'damage_bonus','build','mov','move','native_language','interest_points',
  'credit_rating','dodge','fast_talk','brawl','firearms','stealth','library_use',
  'listen','occult','psychology','spot_hidden','cthulhu_mythos',
])

function normalizeCharacterFieldKey(key:string):string{
  const trimmed=key.trim()
  const lower=trimmed.toLocaleLowerCase('en-US')
  return /^[\x00-\x7f]*$/.test(trimmed)&&caseInsensitiveCharacterFields.has(lower)?lower:trimmed
}

function normalizedCharacterEntries(values:Character['values']):Array<[string,number|string]>{
  const normalized=new Map<string,{value:number|string;priority:number}>()
  for(const [key,value] of Object.entries(values)){
    const normalizedKey=normalizeCharacterFieldKey(key)
    const priority=key===normalizedKey?2:1
    const current=normalized.get(normalizedKey)
    if(!current||priority>current.priority)normalized.set(normalizedKey,{value,priority})
  }
  return [...normalized].map(([key,{value}])=>[key,value])
}

function characterValueRows(values:Character['values']):CharacterValueRow[]{
  return normalizedCharacterEntries(values).map(([key,value])=>({id:nextCharacterValueRowId++,key,value:String(value)}))
}

function parseCharacterValue(value:string):number|string{
  const normalized=value.trim()
  if(/^[+-]?(?:\d+(?:\.\d*)?|\.\d+)(?:e[+-]?\d+)?$/i.test(normalized)){
    const numeric=Number(normalized)
    if(Number.isFinite(numeric))return numeric
  }
  return normalized
}

const characterFieldAliases={
  hp:['hp','生命','生命值','体力'],
  san:['san','理智','理智值'],
  dex:['dex','敏捷'],
  con:['con','体质'],
  siz:['siz','体型'],
  pow:['pow','意志'],
} as const

function numericCharacterField(values:Character['values'],aliases:readonly string[]):number|undefined{
  const entry=normalizedCharacterEntries(values).find(([key])=>aliases.some(alias=>key.toLocaleLowerCase('zh-CN')===alias.toLocaleLowerCase('zh-CN')))
  if(!entry)return undefined
  const value=typeof entry[1]==='number'?entry[1]:Number(entry[1])
  return Number.isFinite(value)?value:undefined
}

function characterStatValue(values:Character['values'],field:'hp'|'san'|'dex',rulePack:string):number|undefined{
  const direct=numericCharacterField(values,characterFieldAliases[field])
  if(direct!==undefined)return direct
  if(field==='dex')return undefined
  const pow=numericCharacterField(values,characterFieldAliases.pow)
  if(field==='san')return pow===undefined?undefined:(rulePack==='coc7'?pow:pow*5)
  const con=numericCharacterField(values,characterFieldAliases.con)
  const siz=numericCharacterField(values,characterFieldAliases.siz)
  if(con===undefined||siz===undefined)return undefined
  return rulePack==='coc7'?Math.floor((con+siz)/10):Math.ceil((con+siz)/2)
}

function campaignIdentityLabel(identity:CampaignIdentity){
  const name=identity.display_name?.trim()||'未记录昵称'
  const idKind=identity.transport_kind==='one_bot11'?'QQ':'OpenID'
  return `${name} · ${idKind} ${identity.external_id}`
}

function characterIdentityLabel(character:Character){
  if(!character.owner_identity_id)return '未绑定 QQ 用户'
  const name=character.owner_display_name?.trim()||'未记录昵称'
  const idKind=character.owner_transport_kind==='one_bot11'?'QQ':'OpenID'
  return `${name} · ${idKind} ${character.owner_external_id??'未知'}`
}

export function CharacterPane({campaignId,rulePack,characters}:{campaignId:string;rulePack:string;characters:Character[]}){
  const client=useQueryClient()
  const [show,setShow]=useState(false)
  const [editing,setEditing]=useState<Character|null>(null)
  const [expanded,setExpanded]=useState<Set<string>>(()=>new Set())
  const [valueRows,setValueRows]=useState<CharacterValueRow[]>([])
  const [editError,setEditError]=useState('')
  const [generated,setGenerated]=useState<Record<string,number>>({})
  const identities=useQuery({queryKey:['campaign-identities',campaignId],queryFn:()=>api<CampaignIdentity[]>(`/campaigns/${campaignId}/identities`)})
  const random=useMutation({mutationFn:()=>api<{values:Record<string,number>}>(`/rules/${rulePack}/characters/generate`,{method:'POST'}),onSuccess:value=>setGenerated(value.values)})
  const create=useMutation({mutationFn:(v:object)=>api(`/campaigns/${campaignId}/characters`,{method:'POST',body:JSON.stringify(v)}),onSuccess:()=>{setShow(false);client.invalidateQueries({queryKey:['characters',campaignId]});client.invalidateQueries({queryKey:['value-history',campaignId]})}})
  const update=useMutation({mutationFn:({id,value}:{id:string;value:object})=>api(`/campaigns/${campaignId}/characters/${id}`,{method:'POST',body:JSON.stringify(value)}),onSuccess:()=>{setEditing(null);setValueRows([]);setEditError('');client.invalidateQueries({queryKey:['characters',campaignId]});client.invalidateQueries({queryKey:['value-history',campaignId]})}})
  function submit(e:FormEvent<HTMLFormElement>){e.preventDefault();const d=new FormData(e.currentTarget);const ownerIdentityId=String(d.get('owner_identity_id')??'');create.mutate({name:d.get('name'),owner_identity_id:ownerIdentityId||null,values:{...generated,hp:Number(d.get('hp')),san:Number(d.get('san')),dex:Number(d.get('dex'))}})}
  function openEdit(character:Character){setEditing(character);setValueRows(characterValueRows(character.values));setEditError('');update.reset()}
  function closeEdit(){setEditing(null);setValueRows([]);setEditError('')}
  function changeValueRow(id:number,field:'key'|'value',value:string){setValueRows(rows=>rows.map(row=>row.id===id?{...row,[field]:value}:row));setEditError('')}
  function addValueRow(){setValueRows(rows=>[...rows,{id:nextCharacterValueRowId++,key:'',value:''}]);setEditError('')}
  function removeValueRow(id:number){setValueRows(rows=>rows.filter(row=>row.id!==id));setEditError('')}
  function saveEdit(e:FormEvent<HTMLFormElement>){
    e.preventDefault()
    if(!editing)return
    const d=new FormData(e.currentTarget)
    const rows=valueRows.map(row=>({...row,key:row.key.trim()}))
    if(rows.some(row=>!row.key)){setEditError('属性名不能为空');return}
    const normalizedRows=rows.map(row=>({...row,key:normalizeCharacterFieldKey(row.key)}))
    const keys=normalizedRows.map(row=>row.key)
    if(new Set(keys).size!==keys.length){setEditError('属性名不能重复（忽略常用属性的大小写）');return}
    const values=Object.fromEntries(normalizedRows.map(row=>[row.key,parseCharacterValue(row.value)]))
    const selectedIdentity=String(d.get('owner_identity_id')??'')
    const identityChange=selectedIdentity===(editing.owner_identity_id??'')
      ? {}
      : selectedIdentity?{owner_identity_id:selectedIdentity}:{clear_owner_identity:true}
    update.mutate({id:editing.id,value:{name:String(d.get('name')??'').trim(),locked:d.get('locked')==='on',values,...identityChange}})
  }
  function toggleExpanded(id:string){setExpanded(current=>{const next=new Set(current);if(next.has(id))next.delete(id);else next.add(id);return next})}
  function clearCharacter(character:Character){if(window.confirm(`确认清空「${character.name}」的全部属性？角色卡本身会保留。`))update.mutate({id:character.id,value:{clear_values:true}})}
  return <>
    <div className="section-actions"><h2>人物卡</h2><button className="primary" onClick={()=>setShow(true)}><Plus size={15}/>新增</button></div>
    <div className="character-grid">{characters.map(character=>{
      const isExpanded=expanded.has(character.id)
      const values=normalizedCharacterEntries(character.values)
      return <article className={cx('character-card',character.locked&&'locked',character.current&&'current',isExpanded&&'expanded')} key={character.id}>
        <header><div className="avatar character-avatar">{character.name.slice(0,1)}</div><div><div className="character-name-line"><h3>{character.name}</h3>{character.current&&<Badge tone="good">当前</Badge>}</div><span>修订 {character.revision} · {values.length} 项属性</span><span className="character-owner" title={characterIdentityLabel(character)}>{characterIdentityLabel(character)}</span></div><div className="character-actions">{character.owner_identity_id&&!character.current&&<button className="icon-button" title="设为当前角色卡" disabled={update.isPending} onClick={()=>update.mutate({id:character.id,value:{select_current:true}})}><Check size={15}/></button>}<button className="icon-button" title={character.locked?'解锁角色卡':'锁定角色卡'} disabled={update.isPending} onClick={()=>update.mutate({id:character.id,value:{locked:!character.locked}})}>{character.locked?<LockKeyhole size={15}/>:<LockOpen size={15}/>}</button><button className="icon-button" title="编辑角色卡" onClick={()=>openEdit(character)}><UserRoundCog size={15}/></button><a className="icon-button" title="导出角色卡 JSON" href={`/api/v1/campaigns/${campaignId}/characters/${character.id}/export`}><Download size={15}/></a><button className="icon-button danger-icon" title="清空角色卡属性" disabled={update.isPending||!values.length} onClick={()=>clearCharacter(character)}><Trash2 size={15}/></button></div></header>
        <div className="stat-row">{(['hp','san','dex'] as const).map(key=><div key={key}><span>{key.toUpperCase()}</span><strong>{String(characterStatValue(character.values,key,rulePack)??'-')}</strong></div>)}</div>
        <button className="character-expand" type="button" aria-expanded={isExpanded} aria-controls={`character-values-${character.id}`} aria-label={`${isExpanded?'收起':'展开'}${character.name}全部属性`} onClick={()=>toggleExpanded(character.id)}><span>{isExpanded?'收起全部属性':'查看全部属性'}</span>{isExpanded?<ChevronUp size={15}/>:<ChevronDown size={15}/>}</button>
        {isExpanded&&<div className="character-value-grid" id={`character-values-${character.id}`} role="region" aria-label={`${character.name}全部属性`}>{values.length?values.map(([key,value])=><div className="character-value-item" key={key}><span>{key}</span><strong>{String(value)}</strong></div>):<span className="character-values-empty">暂无属性</span>}</div>}
      </article>
    })}</div>
    {!characters.length&&<Empty icon={Users} title="暂无人物卡"/>}
    {update.error&&<div className="form-error page-error">{update.error.message}</div>}
    {show&&<Modal title="新增人物卡" onClose={()=>setShow(false)}><form key={JSON.stringify(generated)} className="form-grid" onSubmit={submit}><button type="button" className="secondary wide" disabled={random.isPending} onClick={()=>random.mutate()}><Dices size={15}/>{random.isPending?'生成中':'按当前规则随机生成'}</button><Field label="角色名" name="name" required/><label className="field"><span>绑定 QQ 用户（可选）</span><select name="owner_identity_id" defaultValue=""><option value="">暂不绑定</option>{identities.data?.map(identity=><option value={identity.id} key={identity.id}>{campaignIdentityLabel(identity)}</option>)}</select></label><div className="field-row"><Field label="HP" name="hp" type="number" defaultValue={generated.hp??10}/><Field label="SAN" name="san" type="number" defaultValue={generated.san??50}/><Field label="DEX" name="dex" type="number" defaultValue={generated.dex??50}/></div><div className="modal-actions"><button type="button" className="secondary" onClick={()=>setShow(false)}>取消</button><button className="primary">保存人物卡</button></div></form></Modal>}
    {editing&&<Modal title="编辑人物卡" onClose={closeEdit}><form className="form-grid character-edit-form" onSubmit={saveEdit}><Field label="角色名" name="name" defaultValue={editing.name} required maxLength={64}/><label className="field"><span>绑定 QQ 用户</span><select name="owner_identity_id" defaultValue={editing.owner_identity_id??''}><option value="">解除绑定</option>{identities.data?.map(identity=><option value={identity.id} key={identity.id}>{campaignIdentityLabel(identity)}</option>)}</select></label><label className="check-row"><input type="checkbox" name="locked" defaultChecked={editing.locked}/><span>锁定后禁止群命令和 AI 建议修改数值</span></label><section className="character-values-editor" aria-label="人物卡属性编辑器"><div className="character-value-editor-heading"><strong>属性名</strong><strong>属性值</strong><span/></div>{valueRows.map((row,index)=><div className="character-value-row" key={row.id}><input aria-label={`第 ${index+1} 项属性名`} value={row.key} maxLength={64} autoComplete="off" onChange={event=>changeValueRow(row.id,'key',event.target.value)}/><input aria-label={`${row.key||`第 ${index+1} 项`}属性值`} value={row.value} maxLength={200} autoComplete="off" onChange={event=>changeValueRow(row.id,'value',event.target.value)}/><button type="button" className="icon-button danger-icon character-value-remove" title={`删除${row.key||`第 ${index+1} 项`}属性`} onClick={()=>removeValueRow(row.id)}><Trash2 size={15}/></button></div>)}{!valueRows.length&&<div className="character-value-editor-empty">还没有属性</div>}<button type="button" className="secondary character-value-add" onClick={addValueRow}><Plus size={15}/>添加属性</button></section>{editError&&<div className="form-error" role="alert">{editError}</div>}<div className="modal-actions"><button type="button" className="secondary" onClick={closeEdit}>取消</button><button className="primary" disabled={update.isPending}>保存</button></div></form></Modal>}
  </>
}
function CluePane({campaignId}:{campaignId:string}){
  const client=useQueryClient();const [showClue,setShowClue]=useState(false);const [showNpc,setShowNpc]=useState(false)
  const clues=useQuery({queryKey:['clues',campaignId],queryFn:()=>api<Array<Record<string,unknown>>>('/resources/clues?campaign_id='+campaignId)})
  const npcs=useQuery({queryKey:['npcs',campaignId],queryFn:()=>api<Array<Record<string,unknown>>>('/resources/npcs?campaign_id='+campaignId)})
  const createClue=useMutation({mutationFn:(value:object)=>api('/resources/clues',{method:'POST',body:JSON.stringify(value)}),onSuccess:()=>{setShowClue(false);client.invalidateQueries({queryKey:['clues',campaignId]})}})
  const createNpc=useMutation({mutationFn:(value:object)=>api('/resources/npcs',{method:'POST',body:JSON.stringify(value)}),onSuccess:()=>{setShowNpc(false);client.invalidateQueries({queryKey:['npcs',campaignId]})}})
  function submitClue(e:FormEvent<HTMLFormElement>){e.preventDefault();const d=new FormData(e.currentTarget);createClue.mutate({campaign_id:campaignId,title:d.get('title'),body:d.get('body'),visibility:d.get('visibility')})}
  function submitNpc(e:FormEvent<HTMLFormElement>){e.preventDefault();const d=new FormData(e.currentTarget);createNpc.mutate({campaign_id:campaignId,name:d.get('name'),kind:d.get('kind'),notes:d.get('notes'),values:{}})}
  return <div className="two-columns"><section><div className="section-actions"><h2>线索</h2><button className="icon-button bordered" title="添加线索" onClick={()=>setShowClue(true)}><Plus size={16}/></button></div><div className="stack-list">{clues.data?.map((c,i)=><article key={String(c.id??i)}><span className="clue-index">{String(i+1).padStart(2,'0')}</span><div><strong>{String(c.title)}</strong><p>{String(c.body??'')}</p></div><Badge>{String(c.visibility??'keeper_only')}</Badge></article>)}</div>{!clues.data?.length&&<Empty icon={ClipboardList} title="暂无线索"/>}{showClue&&<Modal title="添加线索" onClose={()=>setShowClue(false)}><form className="form-grid" onSubmit={submitClue}><Field label="标题" name="title" required maxLength={200}/><Field label="内容" name="body" maxLength={10000}/><Select label="可见范围" name="visibility" options={[["keeper_only","仅 KP"],["public","全团可见"]]}/><div className="modal-actions"><button type="button" className="secondary" onClick={()=>setShowClue(false)}>取消</button><button className="primary" disabled={createClue.isPending}>保存线索</button></div></form></Modal>}</section><section><div className="section-actions"><h2>NPC / 怪物</h2><button className="icon-button bordered" title="添加 NPC" onClick={()=>setShowNpc(true)}><Plus size={16}/></button></div><div className="stack-list">{npcs.data?.map((n,i)=><article key={String(n.id??i)}><div className="avatar small-avatar">{String(n.name).slice(0,1)}</div><div><strong>{String(n.name)}</strong><p>{String(n.notes??'')}</p></div><Badge tone="accent">{String(n.kind??'npc')}</Badge></article>)}</div>{!npcs.data?.length&&<Empty icon={Users} title="暂无 NPC"/>}{showNpc&&<Modal title="添加 NPC / 怪物" onClose={()=>setShowNpc(false)}><form className="form-grid" onSubmit={submitNpc}><Field label="名称" name="name" required maxLength={200}/><Select label="类型" name="kind" options={[["npc","NPC"],["monster","怪物"]]}/><Field label="备注" name="notes" maxLength={10000}/><div className="modal-actions"><button type="button" className="secondary" onClick={()=>setShowNpc(false)}>取消</button><button className="primary" disabled={createNpc.isPending}>保存</button></div></form></Modal>}</section></div>
}

function AiDesk({campaignId,suggestions}:{campaignId:string;suggestions:Suggestion[]}){
  const client=useQueryClient();const profiles=useQuery({queryKey:['ai-profiles'],queryFn:()=>api<AiProfile[]>('/ai/profiles'),retry:false});const [question,setQuestion]=useState('');const [answer,setAnswer]=useState('');const [loading,setLoading]=useState(false)
  async function ask(){const profile=profiles.data?.[0];if(!profile||!question.trim())return;setAnswer('');setLoading(true);try{await streamAi({profile_id:profile.id,campaign_id:campaignId,question,message_limit:100},t=>setAnswer(v=>v+t))}catch(e){setAnswer(e instanceof Error?e.message:'AI 请求失败')}finally{setLoading(false)}}
  const generate=useMutation({mutationFn:()=>{const profile=profiles.data?.[0];if(!profile)throw new Error('请先配置 AI');return api<{answer:string;suggestions:Suggestion[];rejected_count:number}>('/ai/suggestions/generate',{method:'POST',body:JSON.stringify({profile_id:profile.id,campaign_id:campaignId,question,message_limit:100})})},onSuccess:value=>{setAnswer(value.answer);client.invalidateQueries({queryKey:['suggestions',campaignId]})}})
  const transition=useMutation({mutationFn:({id,action}:{id:string;action:string})=>api(`/suggestions/${id}/${action}`,{method:'POST'}),onSuccess:()=>{client.invalidateQueries({queryKey:['suggestions',campaignId]});client.invalidateQueries({queryKey:['characters',campaignId]});client.invalidateQueries({queryKey:['value-history',campaignId]})}})
  return <div className="ai-layout"><section className="panel ai-chat"><div className="panel-title"><h2>KP 私有副驾</h2>{profiles.data?.[0]?<Badge tone="good">{profiles.data[0].name}</Badge>:<Link to="/ai"><Badge tone="warn">未配置模型</Badge></Link>}</div><div className="ai-answer">{answer?<p>{answer}</p>:<Empty icon={BrainCircuit} title="等待 KP 提问"/>}</div><div className="ai-compose"><textarea value={question} onChange={e=>setQuestion(e.target.value)} maxLength={4000} placeholder="询问剧情整理、规则检索或数值变化…"/><button className="secondary icon-only" title="分析并生成待确认数值建议" disabled={loading||generate.isPending||!profiles.data?.length||!question.trim()} onClick={()=>generate.mutate()}>{generate.isPending?<RefreshCw className="spin" size={18}/>:<ListChecks size={18}/>}</button><button className="primary icon-only" title="发送给 AI" disabled={loading||generate.isPending||!profiles.data?.length||!question.trim()} onClick={ask}>{loading?<RefreshCw className="spin" size={18}/>:<Sparkles size={18}/>}</button></div>{generate.error&&<div className="form-error">{generate.error.message}</div>}<div className="context-bar"><LockKeyhole size={14}/><span>最近 100 条消息 · 人物卡 · 线索 · 团内资料</span></div></section><aside className="panel suggestion-panel"><div className="panel-title"><h2>待确认变化</h2><Badge tone={suggestions.some(s=>s.status==='pending')?'warn':'neutral'}>{suggestions.filter(s=>s.status==='pending').length}</Badge></div><div className="suggestion-list">{suggestions.filter(s=>s.status==='pending').map(s=><article key={s.id}><header><strong>{s.field.toUpperCase()}</strong><span>{String(s.old_value)}<ChevronRight size={14}/>{String(s.new_value)}</span></header><p>{s.rationale}</p>{s.evidence[0]&&<blockquote>{s.evidence[0].excerpt}</blockquote>}<footer><button className="secondary small" onClick={()=>transition.mutate({id:s.id,action:'reject'})}><X size={14}/>拒绝</button><button className="primary small" onClick={()=>transition.mutate({id:s.id,action:'apply'})}><Check size={14}/>应用</button></footer></article>)}{suggestions.filter(s=>s.status==='applied').slice(0,3).map(s=><article className="applied-suggestion" key={s.id}><span>{s.field.toUpperCase()} 已应用</span><button className="icon-button" title="撤销" onClick={()=>transition.mutate({id:s.id,action:'revert'})}><Undo2 size={15}/></button></article>)}{!suggestions.length&&<Empty icon={ListChecks} title="暂无数值建议"/>}</div></aside></div>
}

type LibraryTab='knowledge'|'decks'|'reply_profiles'|'reply_templates'|'keyword_replies'|'announcements'
type LibraryImportPreview={fileName:string;fileSize:number;package:LibraryPackage;replyTemplateSlots:string[];counts:{knowledge:number;decks:number;deck_entries:number;reply_profiles:number;reply_templates:number;keyword_replies:number;keyword_reply_candidates:number;announcements:number;media:number}}

const LIBRARY_IMPORT_LIMIT=30*1024*1024
const libraryResultLabels:Record<keyof LibraryImportResult,string>={knowledge:'规则词条',decks:'牌堆',deck_entries:'牌堆条目',reply_profiles:'身份模板',reply_templates:'检定文案',keyword_replies:'关键词集合',keyword_reply_candidates:'候选回复',announcements:'公告',media:'图片'}
const libraryReplyEventLabels:Record<string,string>={coc_check:'常规检定',san_check:'SanCheck',growth_check:'成长鉴定',character_rename:'修改名字',temporary_insanity:'临时疯狂',insanity_realtime:'即时疯狂',insanity_summary:'总结疯狂',permanent_insanity:'永久疯狂',hidden_roll:'暗骰'}
const libraryReplyLevelLabels:Record<string,string>={critical:'大成功',extreme:'极难成功',hard:'困难成功',regular:'成功',success:'成功',failure:'失败',fumble:'大失败',triggered:'陷入临时疯狂',avoided:'未陷入临时疯狂',renamed:'改名成功'}

function libraryReplyTemplateSlot(template:LibraryPackage['resources']['reply_templates'][number]){
  const event=libraryReplyEventLabels[template.event_kind]??template.event_kind
  const level=libraryReplyLevelLabels[template.success_level]??template.success_level
  return `${event} · ${level}`
}

function libraryPackagePreview(fileName:string,fileSize:number,value:unknown):LibraryImportPreview{
  if(!value||typeof value!=='object')throw new Error('分享文件不是有效的资料库对象')
  const packageValue=value as Partial<LibraryPackage>&{kind?:unknown;schema_version?:unknown;resources?:unknown;media?:unknown}
  if(packageValue.kind!=='dice_keeper_library')throw new Error('这不是夜骰资料库分享文件')
  if(packageValue.schema_version!==1)throw new Error(`暂不支持资料库分享文件版本 ${String(packageValue.schema_version??'未知')}`)
  if(typeof packageValue.exported_at!=='string'||Number.isNaN(Date.parse(packageValue.exported_at)))throw new Error('分享文件的导出时间无效')
  if(!packageValue.resources||typeof packageValue.resources!=='object')throw new Error('分享文件缺少资源清单')
  const resources=packageValue.resources as Record<string,unknown>
  for(const key of ['knowledge','decks','reply_templates','announcements'])if(!Array.isArray(resources[key]))throw new Error(`分享文件中的 ${key} 资源格式无效`)
  const keywordReplies=resources.keyword_replies===undefined?[]:resources.keyword_replies
  const replyProfiles=resources.reply_profiles===undefined?[]:resources.reply_profiles
  if(!Array.isArray(replyProfiles))throw new Error('分享文件中的 reply_profiles 资源格式无效')
  if(!Array.isArray(keywordReplies))throw new Error('分享文件中的 keyword_replies 资源格式无效')
  if(keywordReplies.some(reply=>!reply||typeof reply!=='object'||!Array.isArray((reply as {candidates?:unknown}).candidates)))throw new Error('分享文件中的关键词回复候选格式无效')
  if(!Array.isArray(packageValue.media))throw new Error('分享文件中的图片资源格式无效')
  const decks=resources.decks as Array<{entries?:unknown}>
  const replyTemplates=(resources.reply_templates as LibraryPackage['resources']['reply_templates']).map(template=>template.event_kind==='coc_check'&&template.success_level==='impale'?{...template,success_level:'extreme'}:template)
  if(decks.some(deck=>!deck||typeof deck!=='object'||!Array.isArray(deck.entries)))throw new Error('分享文件中的牌堆条目格式无效')
  const normalizedResources={...resources,reply_templates:replyTemplates,keyword_replies:keywordReplies} as Record<string,unknown>
  if(Object.prototype.hasOwnProperty.call(resources,'reply_profiles'))normalizedResources.reply_profiles=replyProfiles
  const normalizedPackage={...packageValue,resources:normalizedResources} as LibraryPackage
  const replyTemplateSlots=[...new Set(replyTemplates.map(libraryReplyTemplateSlot))]
  return {fileName,fileSize,package:normalizedPackage,replyTemplateSlots,counts:{knowledge:(resources.knowledge as unknown[]).length,decks:decks.length,deck_entries:decks.reduce((sum,deck)=>sum+(deck.entries as unknown[]).length,0),reply_profiles:Array.isArray(resources.reply_profiles)?resources.reply_profiles.length:0,reply_templates:replyTemplates.length,keyword_replies:keywordReplies.length,keyword_reply_candidates:keywordReplies.reduce((sum,reply)=>sum+((reply as {candidates:unknown[]}).candidates.length),0),announcements:(resources.announcements as unknown[]).length,media:packageValue.media.length}}
}

function formatFileSize(bytes:number){return bytes<=0?'0 B':bytes<1024?`${bytes} B`:bytes<1024*1024?`${Math.round(bytes/1024)} KB`:`${(bytes/1024/1024).toFixed(1)} MB`}
function readTextFile(file:File){return new Promise<string>((resolve,reject)=>{const reader=new FileReader();reader.onload=()=>resolve(String(reader.result??''));reader.onerror=()=>reject(new Error('无法读取分享文件'));reader.readAsText(file)})}

export function LibraryPage({user}:{user:User}){
  const [tab,setTab]=useState<LibraryTab>('knowledge');const [show,setShow]=useState(false);const [drawResult,setDrawResult]=useState('');const [showImport,setShowImport]=useState(false);const [importPreview,setImportPreview]=useState<LibraryImportPreview|null>(null);const [importError,setImportError]=useState('');const [conflictMode,setConflictMode]=useState<LibraryImportConflictMode>('skip_existing');const [importResult,setImportResult]=useState<LibraryImportResult|null>(null);const client=useQueryClient()
  const isReplyProfiles=tab==='reply_profiles'
  const isReplyTemplates=tab==='reply_templates'
  const isKeywordReplies=tab==='keyword_replies'
  const isManagedLibrary= isReplyProfiles||isReplyTemplates||isKeywordReplies
  const canManage=user.role!=='keeper'
  const query=useQuery({queryKey:['library',tab],queryFn:()=>api<Array<Record<string,unknown>>>('/resources/'+tab),enabled:!isManagedLibrary})
  const create=useMutation({mutationFn:(value:object)=>api('/resources/'+tab,{method:'POST',body:JSON.stringify(value)}),onSuccess:()=>{setShow(false);client.invalidateQueries({queryKey:['library',tab]})}})
  const draw=useMutation({mutationFn:(id:string)=>api<{deck_name:string;entry:string;draw_mode:string;remaining_count:number|null;reshuffled:boolean}>(`/decks/${id}/draw`,{method:'POST',body:'{}'}),onSuccess:value=>setDrawResult(`「${value.deck_name}」：${value.entry}${value.remaining_count===null?'':`（剩余 ${value.remaining_count} 项）`}`)})
  const exportLibrary=useMutation({mutationFn:()=>downloadApiFile('/library/export',`DiceKeeper-Library-${new Date().toISOString().slice(0,10).replaceAll('-','')}.json`)})
  const importLibrary=useMutation({mutationFn:({packageValue,mode}:{packageValue:LibraryPackage;mode:LibraryImportConflictMode})=>api<LibraryImportResult>('/library/import',{method:'POST',body:JSON.stringify({package:packageValue,conflict_mode:mode})}),onSuccess:value=>{setImportResult(value);client.invalidateQueries({queryKey:['library']});client.invalidateQueries({queryKey:['reply-templates']});client.invalidateQueries({queryKey:['keyword-replies']})}})
  function submit(e:FormEvent<HTMLFormElement>){e.preventDefault();const d=new FormData(e.currentTarget);const value=tab==='knowledge'?{title:d.get('title'),body_markdown:d.get('body'),source_label:d.get('source_label')}:tab==='decks'?{name:d.get('title'),draw_mode:d.get('draw_mode')}:{title:d.get('title'),body:d.get('body'),active:true};create.mutate(value)}
  function openImport(){setShowImport(true);setImportPreview(null);setImportError('');setImportResult(null);setConflictMode('skip_existing');importLibrary.reset()}
  function closeImport(){setShowImport(false);setImportPreview(null);setImportError('');setImportResult(null);importLibrary.reset()}
  async function selectImportFile(file:File|undefined){setImportPreview(null);setImportResult(null);setImportError('');importLibrary.reset();if(!file)return;if(file.size===0){setImportError('分享文件为空');return}if(file.size>LIBRARY_IMPORT_LIMIT){setImportError('分享文件不能超过 30 MB');return}try{const value:unknown=JSON.parse(await readTextFile(file));setImportPreview(libraryPackagePreview(file.name,file.size,value))}catch(error){setImportError(error instanceof SyntaxError?'无法解析 JSON，请选择完整的夜骰资料库分享文件':error instanceof Error?error.message:'无法读取分享文件')}}
  const resultItems=importResult?Object.entries(importResult) as Array<[keyof LibraryImportResult,{imported:number;skipped?:number;reused?:number}]>:[]
  const resultImported=resultItems.reduce((sum,[,value])=>sum+value.imported,0)
  const tabs:Array<[LibraryTab,string]>=user.role==='keeper'
    ? [['knowledge','规则词条'],['decks','牌堆']]
    : [['knowledge','规则词条'],['decks','牌堆'],['reply_profiles','身份模板'],['reply_templates','检定文案集'],['keyword_replies','关键词回复'],['announcements','公告']]
  return <>
    <PageHeader
      title="资料库"
      meta="规则词条、牌堆与跑团辅助内容"
      actions={canManage?<><button className="secondary" title="导出资料库" disabled={exportLibrary.isPending} onClick={()=>exportLibrary.mutate()}>{exportLibrary.isPending?<RefreshCw className="spin" size={16}/>:<Download size={16}/>}导出</button><button className="secondary" title="导入资料库" onClick={openImport}><Upload size={16}/>导入</button>{!isManagedLibrary&&<button className="primary" onClick={()=>setShow(true)}><Plus size={16}/>{tab==='decks'?'创建牌堆':'新增内容'}</button>}</>:undefined}
    />
    <div className="segmented">{tabs.map(([value,label])=><button key={value} className={tab===value?'active':''} onClick={()=>{setTab(value);setShow(false);setDrawResult('');draw.reset()}}>{label}</button>)}</div>
    {exportLibrary.error&&<div className="form-error page-error">{exportLibrary.error.message}</div>}
    {isReplyProfiles
      ? <ReplyProfileManager/>
      : isReplyTemplates
        ? <ReplyTemplateManager/>
      : isKeywordReplies
        ? <KeywordReplyManager/>
      : <>
        {tab==='decks'&&drawResult&&<section className="deck-draw-result"><Dices size={17}/><strong>{drawResult}</strong></section>}
        {draw.error&&<div className="form-error page-error">{draw.error.message}</div>}
        <div className="panel library-list">{query.isPending?<LoadingRows/>:query.data?.length?query.data.map((v,i)=><article key={String(v.id??i)}><span className="row-icon"><Library size={17}/></span>{tab==='decks'?<Link className="library-main-link" to={`/library/decks/${String(v.id)}`}><strong>{String(v.name??'未命名')}</strong><span>{Number(v.entry_count??(Array.isArray(v.entries)?v.entries.length:0))} 项 · {v.draw_mode==='without_replacement'?'无放回':'有放回'}</span></Link>:<div><strong>{String(v.title??'未命名')}</strong><span>{String(v.source_label??'站内内容')}</span></div>}{tab==='decks'?<button className="icon-button bordered" title={`从${String(v.name??'牌堆')}抽取`} disabled={draw.isPending} onClick={()=>{setDrawResult('');draw.mutate(String(v.id))}}><Dices size={16}/></button>:<ChevronRight size={17}/>}</article>):<Empty icon={Library} title="暂无资料"/>}</div>
        {show&&canManage&&<Modal title={tab==='knowledge'?'新增规则词条':tab==='decks'?'创建牌堆':'新增公告'} onClose={()=>setShow(false)}><form className="form-grid" onSubmit={submit}><Field label={tab==='decks'?'牌堆名称':'标题'} name="title" required maxLength={300}/>{tab!=='decks'&&<Field label="内容" name="body" required maxLength={tab==='knowledge'?200000:20000}/>} {tab==='decks'&&<Select label="抽取模式" name="draw_mode" options={[["with_replacement","有放回"],["without_replacement","无放回（按跑团记录）"]]}/>} {tab==='knowledge'&&<Field label="来源标记" name="source_label" maxLength={200}/>} {create.error&&<div className="form-error">{create.error.message}</div>}<div className="modal-actions"><button type="button" className="secondary" onClick={()=>setShow(false)}>取消</button><button className="primary" disabled={create.isPending}>创建</button></div></form></Modal>}
      </>}
    {showImport&&canManage&&<Modal title="导入资料库" onClose={closeImport}><form className="form-grid" onSubmit={event=>{event.preventDefault();if(importPreview)importLibrary.mutate({packageValue:importPreview.package,mode:conflictMode})}}>{importResult?<><div className="sync-result" role="status"><Check size={18}/><div><strong>导入完成</strong><span>共导入 {resultImported} 项，当前资料库已刷新</span></div></div><div className="managed-capabilities" aria-label="导入结果">{resultItems.map(([key,value])=><div key={key}><Library size={14}/><span>{libraryResultLabels[key]}：导入 {value.imported}{value.skipped?` · 跳过 ${value.skipped}`:''}{value.reused?` · 复用 ${value.reused}`:''}</span></div>)}</div><div className="modal-actions"><button type="button" className="secondary" onClick={()=>{setImportPreview(null);setImportResult(null);setImportError('');importLibrary.reset()}}>继续导入</button><button type="button" className="primary" onClick={closeImport}>完成</button></div></>:<><label className="field"><span>夜骰资料库分享文件</span><input aria-label="夜骰资料库分享文件" type="file" accept=".json,application/json" onChange={event=>selectImportFile(event.target.files?.[0])}/></label>{importPreview&&<><div className="sync-capability"><Database size={18}/><div><strong className="truncate">{importPreview.fileName}</strong><span>格式版本 {importPreview.package.schema_version} · {formatFileSize(importPreview.fileSize)} · 导出于 {fmtTime(importPreview.package.exported_at)}</span></div></div><div className="managed-capabilities" aria-label="分享文件资源数量"><div><BookOpenText size={14}/><span>规则词条 {importPreview.counts.knowledge}</span></div><div><Library size={14}/><span>牌堆 {importPreview.counts.decks}</span></div><div><ListChecks size={14}/><span>牌堆条目 {importPreview.counts.deck_entries}</span></div><div><UserRoundCog size={14}/><span>身份模板 {importPreview.counts.reply_profiles}</span></div><div><MessageSquareText size={14}/><span>检定文案 {importPreview.counts.reply_templates}</span></div><div><MessageSquareText size={14}/><span>关键词集合 {importPreview.counts.keyword_replies}</span></div><div><ListChecks size={14}/><span>候选回复 {importPreview.counts.keyword_reply_candidates}</span></div><div><NotebookTabs size={14}/><span>公告 {importPreview.counts.announcements}</span></div><div><ImagePlus size={14}/><span>图片 {importPreview.counts.media}</span></div></div>{importPreview.replyTemplateSlots.length>0&&<div className="managed-capabilities" aria-label="导入检定文案档位">{importPreview.replyTemplateSlots.map(slot=><div key={slot}><MessageSquareText size={14}/><span>{slot}</span></div>)}</div>}<label className="field"><span>重复内容</span><select aria-label="重复内容" value={conflictMode} onChange={event=>setConflictMode(event.target.value as LibraryImportConflictMode)}><option value="skip_existing">跳过已有内容（推荐）</option><option value="copy">全部导入为副本</option></select></label><div className="sync-limit"><ShieldAlert size={18}/><div><strong>导入内容会成为独立副本</strong><span>导入后在当前站点独立保存；不会覆盖现有资料，也不会携带原站点账号、跑团或审计信息。</span></div></div></>}{importError&&<div className="form-error" role="alert">{importError}</div>}{importLibrary.error&&<div className="form-error" role="alert">{importLibrary.error.message}</div>}<div className="modal-actions"><button type="button" className="secondary" onClick={closeImport}>取消</button><button className="primary" disabled={!importPreview||importLibrary.isPending}>{importLibrary.isPending?'正在导入':'确认导入'}</button></div></>}</form></Modal>}
  </>
}

export function ReplyProfileManager(){
  const client=useQueryClient()
  const query=useQuery({queryKey:['reply-profiles'],queryFn:()=>api<ReplyProfile[]>('/reply-profiles')})
  const [editor,setEditor]=useState<ReplyProfile|null|undefined>(undefined)
  const create=useMutation({mutationFn:(value:object)=>api('/reply-profiles',{method:'POST',body:JSON.stringify(value)}),onSuccess:()=>{setEditor(undefined);client.invalidateQueries({queryKey:['reply-profiles']});client.invalidateQueries({queryKey:['reply-templates']})}})
  const update=useMutation({mutationFn:({id,value}:{id:string;value:object})=>api(`/reply-profiles/${id}`,{method:'POST',body:JSON.stringify(value)}),onSuccess:()=>{setEditor(undefined);client.invalidateQueries({queryKey:['reply-profiles']});client.invalidateQueries({queryKey:['reply-templates']})}})
  const remove=useMutation({mutationFn:(id:string)=>api(`/reply-profiles/${id}`,{method:'DELETE'}),onSuccess:()=>client.invalidateQueries({queryKey:['reply-profiles']})})
  function submit(event:FormEvent<HTMLFormElement>){event.preventDefault();const data=new FormData(event.currentTarget);const value={name:String(data.get('name')??''),description:String(data.get('description')??'')};if(editor)update.mutate({id:editor.id,value:{...value,enabled:data.get('enabled')==='on'}});else create.mutate({...value,clone_from_id:String(data.get('clone_from_id')??'')||null})}
  const profiles=query.data??[]
  return <section className="panel reply-profile-settings">
    <div className="settings-heading"><UserRoundCog size={19}/><div><h2>身份模板</h2><span>每个模板拥有独立的检定、疯狂、暗骰和关键词回复文案</span></div><button className="primary small" onClick={()=>{setEditor(null);create.reset()}}><Plus size={14}/>新建模板</button></div>
    {query.isPending?<LoadingRows/>:profiles.length?<div className="reply-profile-list">{profiles.map(profile=><article className={cx('reply-profile-card',!profile.enabled&&'disabled')} key={profile.id}><div className="reply-profile-card-main"><span className="campaign-symbol"><UserRoundCog size={18}/></span><div><strong>{profile.name}</strong><p>{profile.description||'未填写说明'}</p><span>{profile.template_count??0} 条文案 · {profile.keyword_count??0} 个关键词{profile.is_default?' · 默认模板':''}</span></div></div><div className="reply-profile-card-actions"><Badge tone={profile.enabled?'good':'neutral'}>{profile.enabled?'启用':'停用'}</Badge><button className="icon-button bordered" title={`编辑身份模板：${profile.name}`} onClick={()=>{setEditor(profile);update.reset()}}><Pencil size={15}/></button>{!profile.is_default&&<button className="icon-button danger-icon" title={`删除身份模板：${profile.name}`} disabled={remove.isPending} onClick={()=>window.confirm(`确认删除身份模板「${profile.name}」？`)&&remove.mutate(profile.id)}><Trash2 size={15}/></button>}</div></article>)}</div>:<Empty icon={UserRoundCog} title="尚未创建身份模板"/>}
    {(create.error||update.error||remove.error)&&<div className="form-error page-error">{(create.error||update.error||remove.error)?.message}</div>}
    {editor!==undefined&&<Modal title={editor?'编辑身份模板':'新建身份模板'} onClose={()=>setEditor(undefined)}><form className="form-grid" onSubmit={submit}><Field label="模板名称" name="name" required maxLength={80} defaultValue={editor?.name??''}/><TextAreaField label="模板说明" name="description" rows={4} maxLength={500} defaultValue={editor?.description??''}/>{editor?<label className="check-row"><input type="checkbox" name="enabled" defaultChecked={editor.enabled}/><span>允许群和跑团选择此模板</span></label>:<label className="field"><span>复制文案来源</span><select name="clone_from_id" defaultValue=""><option value="">默认模板</option>{profiles.filter(profile=>profile.enabled&&!profile.is_default).map(profile=><option value={profile.id} key={profile.id}>{profile.name}</option>)}</select></label>}{(create.error||update.error)&&<div className="form-error">{(create.error||update.error)?.message}</div>}<div className="modal-actions"><button type="button" className="secondary" onClick={()=>setEditor(undefined)}>取消</button><button className="primary" disabled={create.isPending||update.isPending}>{editor?'保存':'创建并复制文案'}</button></div></form></Modal>}
  </section>
}

export function KeywordReplyManager(){
  const client=useQueryClient()
  const [profileId,setProfileId]=useState<string|undefined>(undefined)
  const profiles=useQuery({queryKey:['reply-profiles'],queryFn:()=>api<ReplyProfile[]>('/reply-profiles'),retry:false})
  const query=useQuery({queryKey:['keyword-replies',profileId??'default'],queryFn:()=>api<KeywordReply[]>(`/keyword-replies${profileId?`?profile_id=${encodeURIComponent(profileId)}`:''}`)})
  const [expandedSets,setExpandedSets]=useState<Set<string>>(()=>new Set())
  const [candidatePages,setCandidatePages]=useState<Record<string,number>>({})
  const [setPage,setSetPage]=useState(1)
  const [setEditor,setSetEditor]=useState<KeywordReply|null|undefined>(undefined)
  const [candidateEditor,setCandidateEditor]=useState<{set:KeywordReply;candidate:KeywordReply['candidates'][number]|null}|null>(null)
  const [file,setFile]=useState<File|null>(null)
  const [preview,setPreview]=useState('')
  const [clearImage,setClearImage]=useState(false)
  useEffect(()=>{
    if(!profileId){
      const defaultProfile=profiles.data?.find(profile=>profile.is_default)
      if(defaultProfile)setProfileId(defaultProfile.id)
    }
  },[profileId,profiles.data])
  useEffect(()=>{if(!file){setPreview('');return}const url=URL.createObjectURL(file);setPreview(url);return()=>URL.revokeObjectURL(url)},[file])
  const refresh=()=>client.invalidateQueries({queryKey:['keyword-replies']})
  const createSet=useMutation({mutationFn:(value:object)=>api('/keyword-replies',{method:'POST',body:JSON.stringify(value)}),onSuccess:()=>{setSetEditor(undefined);refresh()}})
  const updateSet=useMutation({mutationFn:({id,value}:{id:string;value:object})=>api(`/keyword-replies/${id}`,{method:'POST',body:JSON.stringify(value)}),onSuccess:()=>{setSetEditor(undefined);refresh()}})
  const removeSet=useMutation({mutationFn:(id:string)=>api(`/keyword-replies/${id}`,{method:'DELETE'}),onSuccess:refresh})
  const saveCandidate=useMutation({
    mutationFn:async({set,candidate,content,enabled,position}:{set:KeywordReply;candidate:KeywordReply['candidates'][number]|null;content:string;enabled:boolean;position:number})=>{
      const asset=file?await uploadImage(file,'keyword_reply'):null
      const url=`/keyword-replies/${set.id}/candidates${candidate?'/'+candidate.id:''}`
      return api(url,{method:'POST',body:JSON.stringify({content,image_asset_id:asset?.id??null,clear_image:clearImage,enabled,position})})
    },
    onSuccess:()=>{setCandidateEditor(null);setFile(null);setClearImage(false);refresh()},
  })
  const removeCandidate=useMutation({mutationFn:({setId,id}:{setId:string;id:string})=>api(`/keyword-replies/${setId}/candidates/${id}`,{method:'DELETE'}),onSuccess:refresh})
  const candidatePageSize=5
  const setPageSize=10
  function submitSet(event:FormEvent<HTMLFormElement>){event.preventDefault();const data=new FormData(event.currentTarget);const value={keyword:String(data.get('keyword')??''),enabled:data.get('enabled')==='on',...(profileId?{profile_id:profileId}:{})};if(setEditor)updateSet.mutate({id:setEditor.id,value});else createSet.mutate(value)}
  function openCandidate(set:KeywordReply,candidate:KeywordReply['candidates'][number]|null){setCandidateEditor({set,candidate});setFile(null);setClearImage(false);saveCandidate.reset()}
  function submitCandidate(event:FormEvent<HTMLFormElement>){event.preventDefault();if(!candidateEditor)return;const data=new FormData(event.currentTarget);saveCandidate.mutate({set:candidateEditor.set,candidate:candidateEditor.candidate,content:String(data.get('content')??''),enabled:data.get('enabled')==='on',position:Number(data.get('position')??0)})}
  function toggleSet(setId:string){setExpandedSets(current=>{const next=new Set(current);if(next.has(setId))next.delete(setId);else next.add(setId);return next})}
  function setCandidatePage(setId:string,page:number){setCandidatePages(current=>({...current,[setId]:page}))}
  const currentImage=candidateEditor?.candidate?.image_asset_id
  const keywordSets=query.data??[]
  const setPageCount=Math.max(1,Math.ceil(keywordSets.length/setPageSize))
  const safeSetPage=Math.min(setPage,setPageCount)
  const visibleSets=keywordSets.slice((safeSetPage-1)*setPageSize,safeSetPage*setPageSize)
  return <section className="panel keyword-reply-settings">
    <div className="settings-heading"><MessageSquareText size={19}/><div><h2>关键词回复</h2><span>整条消息精确匹配后，从启用候选中随机回复</span></div>{(profiles.data?.length??0)>0&&<label className="profile-selector"><span>身份模板</span><select aria-label="关键词回复身份模板" value={profileId??''} onChange={event=>{setProfileId(event.target.value||undefined);setExpandedSets(new Set());setSetPage(1)}}>{profiles.data?.map(profile=><option value={profile.id} key={profile.id}>{profile.name}{profile.is_default?'（默认）':''}</option>)}</select></label>}<button className="primary small" onClick={()=>{setSetEditor(null);createSet.reset()}}><Plus size={14}/>新建关键词</button></div>
    <div className="keyword-exact-note"><ShieldCheck size={16}/><span><code>雾灯小姐</code> 会触发，<code>雾灯小姐23134</code> 不会触发；只忽略消息首尾空白。</span></div>
    {query.isPending?<LoadingRows/>:<div className="keyword-reply-list">{visibleSets.map(set=>{
      const expanded=expandedSets.has(set.id)
      const pageCount=Math.max(1,Math.ceil(set.candidates.length/candidatePageSize))
      const page=Math.min(candidatePages[set.id]??1,pageCount)
      const visibleCandidates=set.candidates.slice((page-1)*candidatePageSize,page*candidatePageSize)
      return <section className={cx('keyword-reply-set',!set.enabled&&'disabled')} key={set.id}>
      <header><button type="button" className="keyword-reply-toggle" aria-label={`${expanded?'收起':'展开'}关键词「${set.keyword}」候选`} aria-expanded={expanded} aria-controls={`keyword-candidates-${set.id}`} onClick={()=>toggleSet(set.id)}><span className="keyword-reply-toggle-icon">{expanded?<ChevronUp size={16}/>:<ChevronDown size={16}/>}</span><div><strong>{set.keyword}</strong><span>{set.candidates.length} 条候选 · {set.candidates.filter(candidate=>candidate.enabled).length} 条启用</span></div></button><Badge tone={set.enabled?'good':'neutral'}>{set.enabled?'启用':'停用'}</Badge><button className="secondary small" onClick={()=>openCandidate(set,null)}><Plus size={14}/>添加回复</button><button className="icon-button" title="编辑关键词" onClick={()=>{setSetEditor(set);updateSet.reset()}}><Pencil size={15}/></button><button className="icon-button danger-icon" title="删除关键词" disabled={removeSet.isPending} onClick={()=>window.confirm(`确认删除关键词「${set.keyword}」及全部回复？`)&&removeSet.mutate(set.id)}><Trash2 size={15}/></button></header>
      {expanded&&<div className="keyword-candidate-list" id={`keyword-candidates-${set.id}`}>{set.candidates.length? <>
        {visibleCandidates.map(candidate=><article className={cx(!candidate.enabled&&'disabled',candidate.image_asset_id&&'has-image')} key={candidate.id}>{candidate.image_asset_id&&<img src={`/api/v1/media/assets/${candidate.image_asset_id}`} alt=""/>}<div><p>{candidate.content}</p><span>{candidate.enabled?'参与随机抽取':'已停用'}</span></div><button className="icon-button" title="编辑回复" onClick={()=>openCandidate(set,candidate)}><Pencil size={15}/></button><button className="icon-button danger-icon" title="删除回复" disabled={removeCandidate.isPending} onClick={()=>window.confirm('确认删除这条关键词回复？')&&removeCandidate.mutate({setId:set.id,id:candidate.id})}><Trash2 size={15}/></button></article>)}
        {pageCount>1&&<nav className="keyword-pagination" aria-label={`${set.keyword}候选回复分页`}><button type="button" className="secondary small" disabled={page<=1} onClick={()=>setCandidatePage(set.id,page-1)}>上一页</button><span>第 {page} / {pageCount} 页</span><button type="button" className="secondary small" disabled={page>=pageCount} onClick={()=>setCandidatePage(set.id,page+1)}>下一页</button></nav>}
      </>:<div className="reply-pool-empty">还没有回复候选，此关键词暂时不会触发回复</div>}</div>}
    </section>})}{setPageCount>1&&<nav className="keyword-pagination keyword-set-pagination" aria-label="关键词集合分页"><button type="button" className="secondary small" disabled={safeSetPage<=1} onClick={()=>setSetPage(safeSetPage-1)}>上一页</button><span>第 {safeSetPage} / {setPageCount} 页 · 共 {keywordSets.length} 个关键词</span><button type="button" className="secondary small" disabled={safeSetPage>=setPageCount} onClick={()=>setSetPage(safeSetPage+1)}>下一页</button></nav>}{!keywordSets.length&&<Empty icon={MessageSquareText} title="尚未创建关键词回复"/>}</div>}
    {query.error&&<div className="form-error page-error">{query.error.message}</div>}
    {setEditor!==undefined&&<Modal title={setEditor?'编辑关键词':'新建关键词'} onClose={()=>setSetEditor(undefined)}><form className="form-grid" onSubmit={submitSet}><Field label="精确匹配关键词" name="keyword" defaultValue={setEditor?.keyword??''} required maxLength={200}/><label className="check-row"><input type="checkbox" name="enabled" defaultChecked={setEditor?.enabled??true}/><span>启用此关键词</span></label>{(createSet.error||updateSet.error)&&<div className="form-error">{(createSet.error||updateSet.error)?.message}</div>}<div className="modal-actions"><button type="button" className="secondary" onClick={()=>setSetEditor(undefined)}>取消</button><button className="primary" disabled={createSet.isPending||updateSet.isPending}><Save size={16}/>保存关键词</button></div></form></Modal>}
    {candidateEditor&&<Modal title={candidateEditor.candidate?'编辑关键词回复':'添加关键词回复'} onClose={()=>setCandidateEditor(null)}><form className="form-grid" onSubmit={submitCandidate}><TextAreaField label="回复内容" name="content" rows={5} required maxLength={1500} defaultValue={candidateEditor.candidate?.content??''}/><Field label="排序" name="position" type="number" min="0" max="10000" defaultValue={candidateEditor.candidate?.position??0}/><label className="field"><span>图片（可选）</span><input type="file" accept="image/png,image/jpeg,image/gif,image/webp" onChange={event=>setFile(event.target.files?.[0]??null)}/></label>{(preview||(!clearImage&&currentImage))&&<div className="media-preview"><img src={preview||`/api/v1/media/assets/${currentImage}`} alt="关键词回复图片预览"/><button type="button" className="secondary small" onClick={()=>{setFile(null);setClearImage(true)}}><Trash2 size={14}/>移除图片</button></div>}<label className="check-row"><input type="checkbox" name="enabled" defaultChecked={candidateEditor.candidate?.enabled??true}/><span>参与随机抽取</span></label>{saveCandidate.error&&<div className="form-error">{saveCandidate.error.message}</div>}<div className="modal-actions"><button type="button" className="secondary" onClick={()=>setCandidateEditor(null)}>取消</button><button className="primary" disabled={saveCandidate.isPending}><Save size={16}/>保存回复</button></div></form></Modal>}
  </section>
}

async function uploadImage(file:File,purpose:'deck_entry'|'reply_template'|'keyword_reply'){
  if(file.size===0||file.size>5*1024*1024)throw new Error('图片大小必须在 1 字节到 5MB 之间')
  if(!['image/png','image/jpeg','image/gif','image/webp'].includes(file.type))throw new Error('只允许 PNG、JPEG、GIF 或 WebP 图片')
  const dataUrl=await new Promise<string>((resolve,reject)=>{const reader=new FileReader();reader.onload=()=>resolve(String(reader.result));reader.onerror=()=>reject(new Error('无法读取图片'));reader.readAsDataURL(file)})
  const dataBase64=dataUrl.slice(dataUrl.indexOf(',')+1)
  return api<{id:string}>('/media/assets',{method:'POST',body:JSON.stringify({purpose,filename:file.name,content_type:file.type,data_base64:dataBase64})})
}

export function DeckDetailPage({user}:{user:User}){
  const {id}=useParams<{id:string}>();const client=useQueryClient();const editable=user.role!=='keeper'
  const deck=useQuery({queryKey:['deck',id],queryFn:()=>api<Deck>(`/decks/${id}`),enabled:Boolean(id)})
  const [editing,setEditing]=useState<DeckEntry|null|undefined>(undefined);const [file,setFile]=useState<File|null>(null);const [clearImage,setClearImage]=useState(false);const [preview,setPreview]=useState('');const [showDeckSettings,setShowDeckSettings]=useState(false);const [drawn,setDrawn]=useState<{entry:string;image_asset_id?:string|null;remaining_count:number|null}|null>(null)
  useEffect(()=>{if(!file){setPreview('');return}const url=URL.createObjectURL(file);setPreview(url);return()=>URL.revokeObjectURL(url)},[file])
  const saveEntry=useMutation({mutationFn:async(value:{entry:DeckEntry|null;title:string;body:string;file:File|null;clearImage:boolean})=>{const asset=value.file?await uploadImage(value.file,'deck_entry'):null;return api(`/decks/${id}/entries${value.entry?.id?'/'+value.entry.id:''}`,{method:'POST',body:JSON.stringify({title:value.title,body:value.body,image_asset_id:asset?.id??null,clear_image:value.clearImage})})},onSuccess:()=>{setEditing(undefined);setFile(null);setClearImage(false);client.invalidateQueries({queryKey:['deck',id]});client.invalidateQueries({queryKey:['library','decks']})}})
  const removeEntry=useMutation({mutationFn:(entryId:string)=>api(`/decks/${id}/entries/${entryId}`,{method:'DELETE'}),onSuccess:()=>{client.invalidateQueries({queryKey:['deck',id]});client.invalidateQueries({queryKey:['library','decks']})}})
  const updateDeck=useMutation({mutationFn:(value:object)=>api(`/decks/${id}`,{method:'POST',body:JSON.stringify(value)}),onSuccess:()=>{setShowDeckSettings(false);client.invalidateQueries({queryKey:['deck',id]});client.invalidateQueries({queryKey:['library','decks']})}})
  const deleteDeck=useMutation({mutationFn:()=>api(`/decks/${id}`,{method:'DELETE'}),onSuccess:()=>location.assign('/library')})
  const draw=useMutation({mutationFn:()=>api<{entry:string;image_asset_id?:string|null;remaining_count:number|null}>(`/decks/${id}/draw`,{method:'POST',body:'{}'}),onSuccess:setDrawn})
  function openEditor(entry:DeckEntry|null){setEditing(entry);setFile(null);setClearImage(false);saveEntry.reset()}
  function submitEntry(event:FormEvent<HTMLFormElement>){event.preventDefault();const data=new FormData(event.currentTarget);saveEntry.mutate({entry:editing??null,title:String(data.get('title')??''),body:String(data.get('body')??''),file,clearImage})}
  function submitDeck(event:FormEvent<HTMLFormElement>){event.preventDefault();const data=new FormData(event.currentTarget);updateDeck.mutate({name:data.get('name'),draw_mode:data.get('draw_mode')})}
  if(deck.isPending)return <LoadingRows/>
  if(!deck.data)return <FatalState message={deck.error?.message??'找不到牌堆'}/>
  return <><PageHeader title={deck.data.name} meta={`${deck.data.entry_count} 个牌项 · ${deck.data.draw_mode==='without_replacement'?'无放回':'有放回'}`} actions={<><Link className="secondary" to="/library"><ArrowLeft size={16}/>返回</Link><button className="secondary" onClick={()=>draw.mutate()} disabled={draw.isPending||deck.data.entry_count===0}><Dices size={16}/>抽取</button>{editable&&<button className="icon-button bordered" title="牌堆设置" onClick={()=>setShowDeckSettings(true)}><Settings size={16}/></button>} {editable&&<button className="primary" onClick={()=>openEditor(null)}><Plus size={16}/>添加牌项</button>}</>}/>{draw.error&&<div className="form-error page-error">{draw.error.message}</div>}{drawn&&<section className="deck-draw-preview"><div><Dices size={18}/><strong>{drawn.entry}</strong>{drawn.remaining_count!==null&&<span>剩余 {drawn.remaining_count} 项</span>}</div>{drawn.image_asset_id&&<img src={`/api/v1/media/assets/${drawn.image_asset_id}`} alt="抽中的牌项"/>}</section>}<section className="panel deck-entry-list">{deck.data.entries.length?deck.data.entries.map((entry,index)=><article key={entry.id??`legacy-${index}`}><span className="deck-entry-index">{index+1}</span>{entry.image_asset_id?<img src={`/api/v1/media/assets/${entry.image_asset_id}`} alt=""/>:<span className="deck-entry-image-placeholder"><ImagePlus size={18}/></span>}<div><strong>{entry.title||'未填写标题'}</strong><p>{entry.body||'仅图片牌项'}</p></div>{editable&&entry.id&&<div className="deck-entry-actions"><button className="icon-button" title="编辑牌项" onClick={()=>openEditor(entry)}><Pencil size={16}/></button><button className="icon-button danger-icon" title="删除牌项" onClick={()=>confirm(`确认删除第 ${index+1} 个牌项？`)&&removeEntry.mutate(entry.id!)}><Trash2 size={16}/></button></div>}</article>):<Empty icon={Library} title="牌堆还是空的"/>}</section>{editing!==undefined&&<Modal title={editing?'编辑牌项':'添加牌项'} onClose={()=>setEditing(undefined)}><form className="form-grid" onSubmit={submitEntry}><Field label="标题" name="title" maxLength={200} defaultValue={editing?.title??''}/><TextAreaField label="内容" name="body" maxLength={10000} rows={6} defaultValue={editing?.body??''}/><label className="field"><span>图片</span><input type="file" accept="image/png,image/jpeg,image/gif,image/webp" onChange={event=>setFile(event.target.files?.[0]??null)}/></label>{(preview||(!clearImage&&editing?.image_asset_id))&&<div className="media-preview"><img src={preview||`/api/v1/media/assets/${editing?.image_asset_id}`} alt="牌项图片预览"/><button type="button" className="secondary small" onClick={()=>{setFile(null);setClearImage(true)}}><Trash2 size={14}/>移除图片</button></div>}{saveEntry.error&&<div className="form-error">{saveEntry.error.message}</div>}<div className="modal-actions"><button type="button" className="secondary" onClick={()=>setEditing(undefined)}>取消</button><button className="primary" disabled={saveEntry.isPending}><Save size={16}/>保存牌项</button></div></form></Modal>}{showDeckSettings&&<Modal title="牌堆设置" onClose={()=>setShowDeckSettings(false)}><form className="form-grid" onSubmit={submitDeck}><Field label="牌堆名称" name="name" required maxLength={200} defaultValue={deck.data.name}/><Select label="抽取模式" name="draw_mode" defaultValue={deck.data.draw_mode} options={[["with_replacement","有放回"],["without_replacement","无放回（按跑团记录）"]]}/>{updateDeck.error&&<div className="form-error">{updateDeck.error.message}</div>}<button type="button" className="secondary danger-action" disabled={deleteDeck.isPending} onClick={()=>confirm(`确认删除牌堆「${deck.data.name}」及全部牌项？`)&&deleteDeck.mutate()}><Trash2 size={16}/>删除牌堆</button><div className="modal-actions"><button type="button" className="secondary" onClick={()=>setShowDeckSettings(false)}>取消</button><button className="primary" disabled={updateDeck.isPending}><Save size={16}/>保存设置</button></div></form></Modal>}</>
}

const commandSections=[
  {id:'quick',title:'常用命令',items:[
    ['.help r / rd / ra / sc / ti / persona / st / team / draw / bot','查看短主题帮助'],
    ['.helpCOC规则 / .help 大成功 / .help HP','按主题或关键词查询 COC 规则；OneBot 使用合并转发'],
    ['.ra help','查看 `.ra/.rc/.rb/.rp` 检定用法'],
    ['.r 2d6+3 伤害','通用骰；不写表达式时投 1d100'],
    ['.rd10 / .rd 10 抽签','单骰简写；.rd10 完全等同于 .r1d10，并使用相同的回复与审计记录'],
    ['.r ２Ｄ６＋３ 伤害','兼容全角数字、括号、× 和 ÷'],
    ['.rh 1d100 侦查','暗骰；OneBot 私聊，结果同时进入 KP 网页的暗骰记录'],
    ['.persona list / .persona current','查看可用身份模板或当前模板'],
    ['.persona use 模板名 / .persona group 模板名','切换当前跑团或设置本群默认回复模板（仅 KP/管理员）'],
    ['.persona reset','清除当前跑团覆盖并恢复本群默认模板（仅 KP/管理员）'],
    ['.ra侦查80','显式目标值检定；没有活动团也能执行'],
    ['.rb侦查80 1 / .rp侦查80 1','COC 7 奖励骰 / 惩罚骰'],
    ['.sc 0/1d6','理智检定并更新 SAN；单次损失至少 5 点时自动进行智力检定'],
    ['.ti','抽取即时症状与 1d10 轮持续时间；恐惧/狂躁会追加 D100 子表结果'],
    ['.coc [1-10]','按当前规则包随机生成人物核心属性与派生值，不自动建卡'],
    ['.getbook card / .getbook make','获取原创 COC7 人物卡下载方式 / 查看车卡指南'],
  ]},
  {id:'character',title:'人物卡',items:[
    ['.st 力量65体质55体型64敏捷70','按 QQ 名自动建卡；中文属性可计算 HP 并映射 DEX'],
    ['.st new [角色名] hp=11 san=55','新建人物卡；角色名可以省略'],
    ['.st show / .st list','查看当前卡 / 列出自己的卡'],
    ['.st get','只显示当前卡中明确录入的属性和技能'],
    ['.st set hp=10 san=49','修改当前角色卡属性'],
    ['.st del 魔法 神秘学 / .st rename 新名字','删除属性 / 改名'],
    ['.nn 新名字 / .st use 角色名','快捷改名 / 切换当前角色卡'],
    ['.st lock / .st unlock','锁定或解锁当前角色卡'],
    ['.st export [角色名]','导出带版本信息的角色卡 JSON'],
    ['.st clear confirm / .st clr confirm','确认清空当前卡属性，保留角色卡'],
    ['.st rm [角色名] confirm','确认删除整张人物卡'],
    ['.st cp / .st cp 接收码','私密生成一次性传递码 / 私密接收人物卡'],
    ['.en 侦查 [其他技能]','对当前卡执行成长检定；属性、派生/资源值、信用评级与克苏鲁神话除外'],
    ['.bg [1-10] / .tz [1-10]','抽取人物背景 / 非官方特质；内容可在资料库编辑'],
  ]},
  {id:'campaign',title:'团务与记录',items:[
    ['.team join / leave / observe / play','加入、退出、旁观或返回参团'],
    ['.team list / status','查看团队或自己的身份'],
    ['.team link [绑定码]','跨 QQ 官方与 OneBot 关联身份'],
    ['.log status / tail 5','查看记录状态或最近消息'],
    ['.log on / off','开启或关闭普通群聊记录，仅 KP'],
    ['.bot status / on / off','查看、开启或关闭本群响应；开关仅限授权 KP/管理员'],
  ]},
  {id:'clue',title:'线索',items:[
    ['.clue list / show 1','列出或查看自己可见的线索'],
    ['.clue add 标题 | 正文','添加 KP 私有线索，仅 KP'],
    ['.clue publish 1 / hide 1','公开或隐藏线索，仅 KP'],
    ['.clue delete 1','删除线索，仅 KP'],
  ]},
  {id:'deck',title:'牌堆',items:[
    ['.draw / .deck','列出牌堆；两个命令完全等价'],
    ['.draw 牌堆名 / .deck 牌堆名','公开抽取，支持唯一模糊匹配'],
    ['.drawh 牌堆名','私密抽取；OneBot 私聊，QQ 官方进入 KP 私密事件'],
  ]},
] as const

export function CommandManualPage(){
  const [query,setQuery]=useState('')
  const normalized=query.trim().toLowerCase()
  const sections=commandSections.map(section=>({...section,items:section.items.filter(item=>!normalized||item.join(' ').toLowerCase().includes(normalized))})).filter(section=>section.items.length)
  function copy(command:string){navigator.clipboard?.writeText(command.split(' / ')[0])}
  return <><PageHeader title="命令手册" meta="QQ 官方与 OneBot 11 共用同一套命令" actions={<a className="secondary button-link" href="/api/v1/docs/bot-commands"><Download size={16}/>下载 Markdown</a>}/><section className="command-notice"><CircleHelp size={18}/><div><strong>输入可以更宽松</strong><span>支持 `.ra侦查80`、中文句号、全角数字、换行和连续中文人物卡属性；仍要求命令从消息开头或 @机器人 后开始。</span></div></section><label className="search command-search"><Search size={17}/><input aria-label="搜索命令" value={query} onChange={event=>setQuery(event.target.value)} placeholder="搜索 .st、成长、身份模板、暗骰或线索"/></label><div className="command-layout">{sections.map(section=><section className="command-section" key={section.id}><header><h2>{section.title}</h2><Badge>{section.items.length}</Badge></header><div className="command-list">{section.items.map(([command,description])=><article key={command}><div><code>{command}</code><p>{description}</p></div><button className="icon-button bordered" title="复制命令" onClick={()=>copy(command)}><Copy size={15}/></button></article>)}</div></section>)}</div>{!sections.length&&<Empty icon={Search} title="没有匹配的命令"/>}<section className="notice-band command-limit"><ShieldCheck size={18}/><div><strong>执行边界</strong><span>显式数值的 `.ra/.rb/.rp`、`.ti`、`.bot`、`.persona` 和 `.getbook` 不要求活动团；`.coc/.bg/.tz/.en/.sc/.st/.team/.log/.clue/.draw/.deck` 与省略目标值的检定需要活动团。奖励骰和惩罚骰仅 COC 7 可用。</span></div></section></>
}

function AiSettingsPage({user}:{user:User}){const client=useQueryClient();const [show,setShow]=useState(false);const profiles=useQuery({queryKey:['ai-profiles'],queryFn:()=>api<AiProfile[]>('/ai/profiles')});const create=useMutation({mutationFn:(v:object)=>api('/ai/profiles',{method:'POST',body:JSON.stringify(v)}),onSuccess:()=>{setShow(false);client.invalidateQueries({queryKey:['ai-profiles']})}});function submit(e:FormEvent<HTMLFormElement>){e.preventDefault();const d=new FormData(e.currentTarget);const budget=String(d.get('monthly_token_budget')??'');create.mutate({name:d.get('name'),base_url:d.get('base_url'),api_key:d.get('api_key'),model:d.get('model'),temperature:Number(d.get('temperature')),max_output_tokens:Number(d.get('max_output_tokens')),timeout_seconds:Number(d.get('timeout_seconds')),monthly_token_budget:budget===''?null:Number(budget),system_prompt:d.get('system_prompt')||null})}return <><PageHeader title="AI 配置" meta="OpenAI 兼容接口 · 仅 KP 网页可用" actions={user.role!=='keeper'?<button className="primary" onClick={()=>setShow(true)}><Plus size={16}/>添加配置</button>:undefined}/><div className="panel"><div className="data-table profiles-table"><div className="table-head"><span>配置</span><span>接口</span><span>模型</span><span>温度</span><span>状态</span></div>{profiles.data?.map(p=><div className="table-row" key={p.id}><div className="primary-cell"><span className="row-icon ai"><BrainCircuit size={17}/></span><strong>{p.name}</strong></div><span className="truncate">{p.base_url}</span><code>{p.model}</code><span>{p.temperature}</span><Badge tone={p.enabled?'good':'neutral'}>{p.enabled?'启用':'停用'}</Badge></div>)}</div>{!profiles.data?.length&&<Empty icon={BrainCircuit} title="尚未配置 AI"/>}</div><section className="notice-band"><ShieldCheck size={18}/><div><strong>状态写入隔离</strong><span>模型无法直接修改人物卡、骰点或向 QQ 发送消息</span></div></section>{show&&user.role!=='keeper'&&<Modal title="添加 AI 配置" onClose={()=>setShow(false)}><form className="form-grid" onSubmit={submit}><Field label="配置名称" name="name" required/><Field label="Base URL" name="base_url" defaultValue="https://api.openai.com/v1" required/><Field label="API Key" name="api_key" type="password" required/><Field label="模型" name="model" required/><div className="field-row"><Field label="温度" name="temperature" type="number" min="0" max="2" step="0.1" defaultValue="0.2"/><Field label="输出上限" name="max_output_tokens" type="number" min="64" max="32768" defaultValue="1200"/><Field label="超时（秒）" name="timeout_seconds" type="number" min="1" max="300" defaultValue="60"/></div><Field label="月 Token 额度" name="monthly_token_budget" type="number" min="0" placeholder="留空为不限"/><Field label="系统提示词（可选）" name="system_prompt" maxLength={20000}/><div className="modal-actions"><button type="button" className="secondary" onClick={()=>setShow(false)}>取消</button><button className="primary">加密保存</button></div></form></Modal>}</>}

function AuditPage({user}:{user:User}){const audit=useQuery({queryKey:['audit'],queryFn:()=>api<AuditEvent[]>('/audit?limit=200'),enabled:user.role!=='keeper'});if(user.role==='keeper')return <Empty icon={ShieldCheck} title="审计记录仅管理员可见"/>;return <><PageHeader title="审计" meta="敏感操作与状态变更"/><div className="panel timeline">{audit.data?.map(e=><article key={e.id}><span className="timeline-dot"/><div><strong>{e.action}</strong><span>{e.resource_type} · {fmtTime(e.occurred_at)}</span></div></article>)}{!audit.data?.length&&<Empty icon={FileClock} title="暂无审计记录"/>}</div></>}
const replyLevelLabels:Record<ReplyTemplateLevel,string>={critical:'大成功',extreme:'极难成功',hard:'困难成功',regular:'成功',failure:'失败',fumble:'大失败',success:'成功',triggered:'陷入临时疯狂',avoided:'未陷入临时疯狂',renamed:'改名成功',symptom_1:'症状 1',symptom_2:'症状 2',symptom_3:'症状 3',symptom_4:'症状 4',symptom_5:'症状 5',symptom_6:'症状 6',symptom_7:'症状 7',symptom_8:'症状 8',symptom_9:'症状 9（恐惧症）',symptom_10:'症状 10（狂躁症）',permanent:'永久疯狂',private_result:'私聊结果',delivered:'群内私发成功提示',delivery_failed:'群内私发失败提示',official_notice:'QQ 官方降级提示'}
const checkPreviewRolls:Partial<Record<ReplyTemplateLevel,string>>={critical:'5',extreme:'15',hard:'39',regular:'60',failure:'85',fumble:'100'}

type InsanityPreviewSymptom={title:string;description:string;english?:string}

const realtimeInsanitySymptoms:InsanityPreviewSymptom[]=[
  {title:'失忆',description:'调查员忘记了从最近一次身处安全地点起发生的事情，对眼前局势一片茫然。'},
  {title:'假性残疾',description:'调查员因强烈心理冲击暂时失去一种感官，或无法正常使用一侧肢体。'},
  {title:'暴力倾向',description:'调查员失去克制，可能把最近的人或物当成威胁并发起攻击。'},
  {title:'偏执',description:'调查员认定周围的人正在欺骗、监视或伤害自己，难以信任任何解释。'},
  {title:'人际依赖',description:'调查员把眼前某人错认成自己经历中的重要人物，并按照这种错认采取行动。'},
  {title:'昏厥',description:'调查员被冲击压垮而失去意识，倒地后无法主动行动。'},
  {title:'逃避行为',description:'调查员会用任何手段逃离当前位置，即使这意味着抛下同伴或开走唯一交通工具。'},
  {title:'歇斯底里',description:'调查员出现无法控制的哭泣、尖叫、大笑或其他强烈情绪反应。'},
  {title:'恐惧',description:'调查员形成新的强烈恐惧；继续投恐惧症状表，或由 KP 选择恐惧源。'},
  {title:'狂躁',description:'调查员形成新的强迫性迷恋；继续投狂躁症状表，或由 KP 选择诱因。'},
]
const summaryInsanitySymptoms:InsanityPreviewSymptom[]=[
  {title:'失忆',english:'Amnesia',description:'调查员在陌生的地方回过神来，并暂时忘记了自己是谁；记忆会随时间逐渐恢复。'},
  {title:'被窃',english:'Robbed',description:'调查员恢复清醒时身体无恙，但有价值的随身物品已经遗失；重要物品是否被窃由幸运检定决定。'},
  {title:'遍体鳞伤',english:'Battered',description:'调查员醒来时满身拳痕与瘀伤，生命值降至疯狂前的一半，但不会因此造成重伤。'},
  {title:'暴力倾向',english:'Violence',description:'调查员沉浸在强烈的暴力与破坏欲中；伤害了谁、破坏了什么以及是否保留记忆由 KP 决定。'},
  {title:'极端信念',english:'Ideology/Beliefs',description:'调查员以极端而疯狂的方式践行背景中的一项思想或信念。'},
  {title:'重要之人',english:'Significant People',description:'调查员不顾一切地接近背景中的重要之人，并围绕这段关系采取行动。'},
  {title:'被收容',english:'Institutionalized',description:'调查员在精神病院病房或警察局牢房中回过神来，并可能慢慢想起自己为何被关在这里。'},
  {title:'逃避行为',english:'Flee in panic',description:'调查员恢复清醒时已经身处远方，也许迷失在荒野，或正在驶向远方的交通工具上。'},
  {title:'恐惧',english:'Phobia',description:'调查员患上一种新的恐惧症；继续投恐惧症状表，或由 KP 选择恐惧源。'},
  {title:'狂躁',english:'Mania',description:'调查员患上一种新的狂躁症；继续投狂躁症状表，或由 KP 选择诱因。'},
]

function fallbackInsanityPreview(eventKind:ReplyTemplate['event_kind'],level:ReplyTemplateLevel):Record<string,string>{
  if(eventKind!=='insanity_realtime'&&eventKind!=='insanity_summary')return {}
  const match=/^symptom_(\d+)$/.exec(level)
  const roll=match?Number(match[1]):NaN
  if(!Number.isInteger(roll)||roll<1||roll>10)return {}
  const symptom=eventKind==='insanity_summary'?summaryInsanitySymptoms[roll-1]:realtimeInsanitySymptoms[roll-1]
  if(!symptom)return {}
  const secondary=roll===9
    ? {table:'恐惧症状',roll:'96',title:'女巫恐惧症',english:'Wiccaphobia',description:'对女巫与巫术的恐惧。'}
    : roll===10
      ? {table:'狂躁症状',roll:'96',title:'手术狂',english:'Tomomania',description:'对进行手术的不正常爱好。'}
      : null
  return {
    symptom_roll:String(roll),
    symptom_title:symptom.title,
    symptom_english_title:symptom.english??'',
    symptom_description:symptom.description,
    duration:'8',
    duration_unit:eventKind==='insanity_summary'?'小时':'轮',
    secondary_detail:secondary?`\n${secondary.table}：1d100=${secondary.roll} 【${secondary.title}（${secondary.english}）】${secondary.description}`:'',
    secondary_table:secondary?.table??'',
    secondary_roll:secondary?.roll??'',
    secondary_title:secondary?.title??'',
    secondary_english_title:secondary?.english??'',
    secondary_description:secondary?.description??'',
  }
}

function renderReplyPreview(template:string,eventKind:ReplyTemplate['event_kind'],level:ReplyTemplateLevel,previewValues?:Record<string,string>){
  const roll=eventKind==='coc_check'
    ? checkPreviewRolls[level]??'39'
    : eventKind==='san_check'
      ? level==='critical'?'5':level==='fumble'?'100':level==='success'?'39':'66'
      : eventKind==='growth_check'
        ? level==='success'?'90':'40'
        : level==='triggered'?'40':'70'
  const resultLevel=eventKind==='temporary_insanity'
    ? level==='triggered'?'成功':'失败'
    : eventKind==='insanity_realtime'||eventKind==='insanity_summary'
      ? replyLevelLabels[level]
      : eventKind==='permanent_insanity'
        ? '永久疯狂'
    : eventKind==='hidden_roll'
      ? level==='private_result'?'1d100=39':'已处理'
      : replyLevelLabels[level]
  const values:Record<string,string>={name:'示例玩家',display_name:'示例玩家',old_name:'旧角色名',new_name:'雾灯小姐',skill:'侦查',expression:'1d100',roll,target:eventKind==='coc_check'?'80':eventKind==='growth_check'?'75':'65',group_id:'10001',result:'1d100=39',level:resultLevel,dice:'',rule_pack:'COC 7版',success_loss:'0',failure_loss:'1d6',loss_expression:'1d6',loss:'5',san_before:'65',san_after:'60',increase:'6',old_value:'75',new_value:'81',symptom_roll:'9',symptom_title:'恐惧',symptom_english_title:'Phobia',symptom_description:'调查员形成新的强烈恐惧。',duration:'8',duration_unit:eventKind==='insanity_summary'?'小时':'轮',secondary_detail:'\n恐惧症状：1d100=96 【女巫恐惧症（Wiccaphobia）】',secondary_table:'恐惧症状',secondary_roll:'96',secondary_title:'女巫恐惧症',secondary_english_title:'Wiccaphobia',secondary_description:'对女巫与巫术的恐惧。',...fallbackInsanityPreview(eventKind,level),...previewValues}
  return template.replace(/\{([a-z_]+)\}/g,(match,key)=>values[key]??match)
}

type ReplyTemplateEditor = {
  item: ReplyTemplate|null
  source?: ReplyTemplate
  event: ReplyTemplateEvent
  level: ReplyTemplateEvent['levels'][number]
}

export function ReplyTemplateManager(){
  const client=useQueryClient()
  const textarea=useRef<HTMLTextAreaElement>(null)
  const [eventId,setEventId]=useState<ReplyTemplate['event_kind']>('coc_check')
  const [expandedLevels,setExpandedLevels]=useState<Set<string>>(()=>new Set())
  const [editor,setEditor]=useState<ReplyTemplateEditor|null>(null)
  const [text,setText]=useState('')
  const [enabled,setEnabled]=useState(true)
  const [file,setFile]=useState<File|null>(null)
  const [clearImage,setClearImage]=useState(false)
  const [variable,setVariable]=useState('name')
  const [preview,setPreview]=useState('')
  const [profileId,setProfileId]=useState<string|undefined>(undefined)
  const query=useQuery({queryKey:['reply-templates',profileId??'default'],queryFn:()=>api<ReplyTemplateCollection>(`/reply-templates${profileId?`?profile_id=${encodeURIComponent(profileId)}`:''}`)})
  useEffect(()=>{
    if(!profileId&&query.data?.selected_profile_id)setProfileId(query.data.selected_profile_id)
  },[profileId,query.data?.selected_profile_id])

  useEffect(()=>{
    if(!file){setPreview('');return}
    const url=URL.createObjectURL(file)
    setPreview(url)
    return()=>URL.revokeObjectURL(url)
  },[file])

  const save=useMutation({
    mutationFn:async()=>{
      if(!editor)throw new Error('没有选中的回复文案')
      const asset=file?await uploadImage(file,'reply_template'):null
      const imageAssetId=file?asset?.id??null:clearImage?null:editor.source?.image_asset_id??null
      const common={template_text:text,image_asset_id:imageAssetId,enabled}
      const profile={...(profileId?{profile_id:profileId}:{})}
      return editor.item
        ? api('/reply-templates/'+editor.item.id,{method:'POST',body:JSON.stringify({...common,clear_image:clearImage})})
        : api('/reply-templates',{method:'POST',body:JSON.stringify({...common,...profile,event_kind:editor.event.id,success_level:editor.level.id,position:0})})
    },
    onSuccess:()=>{
      setEditor(null)
      setFile(null)
      setClearImage(false)
      client.invalidateQueries({queryKey:['reply-templates']})
    },
  })
  const remove=useMutation({
    mutationFn:(id:string)=>api('/reply-templates/'+id,{method:'DELETE'}),
    onSuccess:()=>client.invalidateQueries({queryKey:['reply-templates']}),
  })
  const activeEvent=query.data?.events.find(event=>event.id===eventId)??query.data?.events[0]

  function selectEvent(id:ReplyTemplate['event_kind']){
    setEventId(id)
    setExpandedLevels(new Set())
  }
  function toggleLevel(key:string){
    setExpandedLevels(current=>{
      const next=new Set(current)
      if(next.has(key))next.delete(key)
      else next.add(key)
      return next
    })
  }

  function defaultTemplate(eventKind:ReplyTemplate['event_kind']){
    return eventKind==='san_check'
      ? '{name}的SanCheck: {roll}/{target} 【{level}】'
      : eventKind==='growth_check'
        ? '{name}的{skill}成长鉴定：{expression}={roll}/{target} 【{level}】'
      : eventKind==='character_rename'
          ? '{display_name}将角色卡「{old_name}」改名为「{new_name}」。'
      : eventKind==='temporary_insanity'
        ? '智力鉴定 {expression}={roll}/{target} 【{level}】'
      : eventKind==='insanity_realtime'
        ? '{name}的疯狂发作：1d10={symptom_roll} 【{symptom_title}】{symptom_description}{secondary_detail} 这一发作会持续 1d10={duration} {duration_unit}。'
      : eventKind==='insanity_summary'
        ? '{name}的不定时疯狂：1d10={symptom_roll} 【{symptom_title}（{symptom_english_title}）】{symptom_description}{secondary_detail} 调查员将在 1d10={duration} {duration_unit} 后恢复清醒。'
      : eventKind==='permanent_insanity'
        ? '{name}的 SAN 已降至 0，进入永久性疯狂。最终结局由 KP 决定。'
        : eventKind==='hidden_roll'
          ? '暗骰结果（群 {group_id}）：{result}'
          : '{name}进行的{skill}鉴定结果:{expression}={roll}/{target} 【{level}】'
  }
  function defaultTemplateFor(event:ReplyTemplateEvent,level:ReplyTemplateEditor['level']){
    const stored=query.data?.templates.find(item=>item.is_default&&item.event_kind===event.id&&item.success_level===level.id)?.template_text
    if(stored)return stored
    if(event.id==='hidden_roll'){
      return level.id==='delivered'
        ? '{name}进行了一次暗骰，结果已通过私聊发送。'
        : level.id==='delivery_failed'
          ? '{name}的暗骰结果无法私发，请先添加机器人好友后重试。'
          : level.id==='official_notice'
            ? '{name}进行了一次暗骰。QQ 官方机器人暂不支持群临时会话，结果不会在群内公开；KP 可在网页工作台查看。'
            : defaultTemplate(event.id)
    }
    return defaultTemplate(event.id)
  }
  function open(event:ReplyTemplateEvent,level:ReplyTemplateEditor['level'],item:ReplyTemplate|null,copy=false){
    const source=copy?item??undefined:undefined
    setEditor({event,level,item:copy?null:item,source})
    setText(copy?source?.template_text??defaultTemplateFor(event,level):item?.template_text??defaultTemplateFor(event,level))
    setEnabled(copy?true:item?.enabled??true)
    setFile(null)
    setClearImage(false)
    setVariable((level.variables??event.variables)[0]??'name')
    save.reset()
  }
  function insert(){
    const token='{'+variable+'}'
    const element=textarea.current
    if(!element){setText(value=>value+token);return}
    const start=element.selectionStart
    const end=element.selectionEnd
    setText(value=>value.slice(0,start)+token+value.slice(end))
    requestAnimationFrame(()=>{element.focus();element.setSelectionRange(start+token.length,start+token.length)})
  }

  const editorImageAssetId=editor?.item?.image_asset_id??editor?.source?.image_asset_id
  return <section className="panel reply-template-settings">
    <div className="settings-heading"><MessageSquareText size={19}/><div><h2>检定文案集</h2><span>每次从对应结果档位的启用文案中随机抽取</span></div>{(query.data?.profiles?.length??0)>0&&<label className="profile-selector"><span>身份模板</span><select aria-label="检定文案身份模板" value={profileId??query.data?.selected_profile_id??''} onChange={event=>{setProfileId(event.target.value||undefined);setExpandedLevels(new Set());setEditor(null)}}>{query.data?.profiles?.map(profile=><option value={profile.id} key={profile.id}>{profile.name}{profile.is_default?'（默认）':''}</option>)}</select></label>}</div>
    {query.isPending?<LoadingRows/>:<>
      {query.data&&<div className="template-event-tabs" role="tablist" aria-label="文案事件">{query.data.events.map(event=><button role="tab" aria-selected={activeEvent?.id===event.id} className={activeEvent?.id===event.id?'active':''} key={event.id} onClick={()=>selectEvent(event.id)}>{event.label}</button>)}</div>}
      {activeEvent&&<div className="reply-pool">
        <div className="reply-pool-intro"><strong>{activeEvent.label}</strong><span>{activeEvent.description}</span></div>
        {activeEvent.levels.map(level=>{
          const items=query.data?.templates.filter(item=>item.event_kind===activeEvent.id&&item.success_level===level.id)??[]
          const customItems=items.filter(item=>!item.is_default)
          const defaultItem=items.find(item=>item.is_default)
          const enabledCount=customItems.filter(item=>item.enabled).length
          const levelKey=activeEvent.id+':'+level.id
          const expanded=expandedLevels.has(levelKey)
          const entriesId='reply-pool-entries-'+activeEvent.id+'-'+level.id
          return <section className="reply-pool-level" key={level.id}>
            <header>
              <button type="button" className="reply-level-toggle" aria-label={`${expanded?'收起':'展开'}${level.label}文案`} aria-expanded={expanded} aria-controls={entriesId} onClick={()=>toggleLevel(levelKey)}>
                <span className="reply-level-toggle-icon">{expanded?<ChevronUp size={16}/>:<ChevronDown size={16}/>}</span>
                <span className={cx('reply-level-mark',level.id)}/>
                <div><strong>{level.label}</strong><span>{customItems.length} 条自定义 · {enabledCount} 条启用{defaultItem?' · 含默认示例':''}</span></div>
              </button>
              <button className="secondary small" onClick={()=>open(activeEvent,level,null)}><Plus size={14}/>添加</button>
            </header>
            {expanded&&<div className="reply-pool-entries" id={entriesId}>
              {items.length?items.map(item=>{
                const isDefault=item.is_default
                return <article className={cx(item.enabled?'':'disabled',isDefault&&'reply-default-entry')} key={item.id}>
                  <button className="reply-pool-entry-main" title={isDefault?'以此为参考新增':'编辑文案'} onClick={()=>open(activeEvent,level,item,isDefault)}>
                    <div>
                      <span>{renderReplyPreview(item.template_text,item.event_kind,item.success_level,level.preview_values)}</span>
                      <div className="reply-template-entry-meta">
                        <small>{isDefault?'默认示例 · 无自定义时作为回退':item.enabled?'参与随机抽取':'已停用'}</small>
                        {isDefault&&<Badge tone="accent">默认示例</Badge>}
                      </div>
                    </div>
                    {item.image_asset_id&&<img src={'/api/v1/media/assets/'+item.image_asset_id} alt=""/>}
                    {isDefault?<Copy size={15}/>:<Pencil size={15}/>}
                  </button>
                  {isDefault
                    ? <button type="button" className="secondary small reply-template-copy" onClick={()=>open(activeEvent,level,item,true)}><Copy size={14}/>以此为参考新增</button>
                    : <button type="button" className="icon-button danger-icon" title="删除文案" disabled={remove.isPending} onClick={()=>confirm('确认删除这条候选文案？')&&remove.mutate(item.id)}><Trash2 size={15}/></button>}
                </article>
              }) : <div className="reply-pool-empty">此档位没有文案，将使用内置基础回复</div>}
            </div>}
          </section>
        })}
      </div>}
    </>}
    {query.error&&<div className="form-error page-error">{query.error.message}</div>}
    {editor&&<Modal title={(editor.item?'编辑':editor.source?'以此为参考新增':'添加')+editor.level.label+'文案'} onClose={()=>setEditor(null)}>
      <form className="form-grid" onSubmit={event=>{event.preventDefault();save.mutate()}}>
        {editor.source&&<div className="template-reference-note"><Copy size={15}/><span>这是默认示例的副本，保存后会创建自定义文案，不会修改默认示例。</span></div>}
        <label className="field"><span>回复文案</span><textarea ref={textarea} value={text} rows={6} maxLength={1500} required onChange={event=>setText(event.target.value)}/></label>
        <div className="template-variable-control"><select aria-label="模板变量" value={variable} onChange={event=>setVariable(event.target.value)}>{(editor.level.variables??editor.event.variables).map(value=><option value={value} key={value}>{'{'+value+'}'}</option>)}</select><button type="button" className="secondary" onClick={insert}><Plus size={15}/>插入</button></div>
        <label className="field"><span>图片</span><input type="file" accept="image/png,image/jpeg,image/gif,image/webp" onChange={event=>setFile(event.target.files?.[0]??null)}/></label>
        {(preview||(!clearImage&&editorImageAssetId))&&<div className="media-preview"><img src={preview||('/api/v1/media/assets/'+editorImageAssetId)} alt="回复图片预览"/><button type="button" className="secondary small" onClick={()=>{setFile(null);setClearImage(true)}}><Trash2 size={14}/>移除图片</button></div>}
        <label className="check-row"><input type="checkbox" checked={enabled} onChange={event=>setEnabled(event.target.checked)}/><span>参与此档位的随机抽取</span></label>
        <section className="reply-template-preview"><span>预览</span><p>{renderReplyPreview(text,editor.event.id,editor.level.id,editor.level.preview_values)}</p>{editor.event.id==='san_check'&&<code>san=65-5=60</code>}</section>
        {save.error&&<div className="form-error">{save.error.message}</div>}
        <div className="modal-actions"><button type="button" className="secondary" onClick={()=>setEditor(null)}>取消</button><button className="primary" disabled={save.isPending}><Save size={16}/>保存文案</button></div>
      </form>
    </Modal>}
  </section>
}

type ChatMediaCacheStats={
  image_count:number
  total_bytes:number
  campaign_count:number
  deleted_images?:number
  deleted_bytes?:number
  affected_campaigns?:number
}

export function ChatMediaCacheCard({user}:{user:User}){
  const client=useQueryClient()
  const stats=useQuery({
    queryKey:['chat-media-cache'],
    queryFn:()=>api<ChatMediaCacheStats>('/maintenance/chat-media'),
    enabled:user.role!=='keeper',
  })
  const clear=useMutation({
    mutationFn:()=>api<ChatMediaCacheStats>('/maintenance/chat-media',{method:'DELETE'}),
    onSuccess:value=>client.setQueryData(['chat-media-cache'],value),
  })
  if(user.role==='keeper')return null
  function clearCache(){
    if((stats.data?.image_count??0)===0||clear.isPending)return
    if(window.confirm(`确认清空 ${stats.data?.image_count??0} 张团聊图片缓存？旧消息中的图片将无法恢复。`))clear.mutate()
  }
  const data=clear.data??stats.data
  return <section className="panel settings-section">
    <div className="settings-heading"><ImagePlus size={19}/><div><h2>团聊图片缓存</h2><span>收到 CQ 图片时由本地持久化</span></div></div>
    <div className="setting-row"><div><strong>{stats.isPending?'正在统计':`${data?.image_count??0} 张图片`}</strong><span>{data?`${formatFileSize(data.total_bytes)} · ${data.campaign_count} 个跑团`:'读取数据库占用'}</span></div><Badge tone={(data?.image_count??0)>0?'accent':'neutral'}>{(data?.image_count??0)>0?'已缓存':'空'}</Badge></div>
    <button className="secondary wide danger-action" disabled={stats.isPending||clear.isPending||(data?.image_count??0)===0} onClick={clearCache}><Trash2 size={16}/>{clear.isPending?'正在清理':'清空图片缓存'}</button>
    {clear.data&&<div className="sync-result cache-clear-result" role="status"><Check size={17}/><div><strong>图片缓存已清空</strong><span>删除 {clear.data.deleted_images??0} 张图片，释放附件表 {formatFileSize(clear.data.deleted_bytes??0)}</span></div></div>}
    {stats.error&&<div className="form-error">缓存统计失败：{stats.error.message}</div>}
    {clear.error&&<div className="form-error">清理失败：{clear.error.message}</div>}
  </section>
}

export function SettingsPage({user}:{user:User}){
  const rules=useQuery({queryKey:['rules'],queryFn:()=>api<RulePack[]>('/rules')})
  return <><PageHeader title="设置" meta="规则包、数据与安全状态"/><div className="settings-grid"><section className="panel settings-section"><div className="settings-heading"><Dices size={19}/><div><h2>规则包</h2><span>内置且独立版本化</span></div></div>{rules.data?.map(r=><div className="setting-row" key={r.id}><div><strong>{r.name}</strong><span>{r.fields.length} 个基础字段</span></div><Badge tone={r.supports_bonus_dice?'accent':'neutral'}>{r.supports_bonus_dice?'奖惩骰':'标准检定'}</Badge></div>)}</section><section className="panel settings-section"><div className="settings-heading"><ShieldCheck size={19}/><div><h2>访问控制</h2><span>{roleName(user.role)}</span></div></div><div className="setting-row"><div><strong>会话保护</strong><span>HttpOnly · SameSite=Strict · CSRF</span></div><Badge tone="good">已启用</Badge></div><div className="setting-row"><div><strong>外部注册</strong><span>KP 由管理员邀请</span></div><Badge>关闭</Badge></div></section>{user.role!=='keeper'&&<InviteManager/>}<section className="panel settings-section"><div className="settings-heading"><Database size={19}/><div><h2>数据</h2><span>PostgreSQL 持久化</span></div></div><button className="secondary wide"><Download size={16}/>下载站点清单</button></section><ChatMediaCacheCard user={user}/></div></>
}

export function InviteManager(){
  const groups=useQuery({queryKey:['groups'],queryFn:()=>api<Group[]>('/groups')})
  const [groupId,setGroupId]=useState('')
  const selected=groups.data?.find(group=>group.id===groupId)
  const create=useMutation({
    mutationFn:(id:string)=>api<{invite_url:string}>('/invitations',{
      method:'POST',body:JSON.stringify({role:'keeper',group_id:id,expires_days:7}),
    }),
  })
  const url=selected&&create.variables===selected.id?create.data?.invite_url:undefined
  return <section className="panel settings-section">
    <div className="settings-heading"><UserRoundCog size={19}/><div><h2>邀请 KP</h2><span>邀请仅授予所选群的访问权限</span></div></div>
    <label className="field invite-group">授权群
      <select value={selected?.id??''} disabled={!groups.data?.length||create.isPending}
        onChange={event=>{setGroupId(event.target.value);create.reset()}}>
        <option value="">{groups.data?.length?'请选择要授权的群':'请先添加群'}</option>
        {groups.data?.map(group=><option key={group.id} value={group.id}>{group.name} · {group.external_id}</option>)}
      </select>
    </label>
    {create.error&&<div className="form-error">{create.error.message}</div>}
    {url?<div className="invite-result"><input aria-label="KP 邀请链接" readOnly value={url}/><button className="secondary" onClick={()=>navigator.clipboard.writeText(url)}>复制</button></div>
      :<button className="secondary wide" disabled={!selected||create.isPending} onClick={()=>selected&&create.mutate(selected.id)}><Plus size={16}/>生成 7 天邀请链接</button>}
  </section>
}

function Modal({title,onClose,children}:{title:string;onClose:()=>void;children:ReactNode}){
  const dialogRef=useRef<HTMLElement>(null)
  const onCloseRef=useRef(onClose)
  useEffect(()=>{onCloseRef.current=onClose},[onClose])
  useEffect(()=>{
    const dialog=dialogRef.current
    const previousFocus=document.activeElement instanceof HTMLElement?document.activeElement:null
    const previousOverflow=document.body.style.overflow
    document.body.style.overflow='hidden'
    const focusable=()=>Array.from(dialog?.querySelectorAll<HTMLElement>('a[href],button:not([disabled]),input:not([disabled]),select:not([disabled]),textarea:not([disabled]),[tabindex]:not([tabindex="-1"])')??[]).filter(element=>element.getClientRects().length>0)
    focusable()[0]?.focus()
    const handleKeyDown=(event:KeyboardEvent)=>{
      if(event.key==='Escape'){event.preventDefault();onCloseRef.current();return}
      if(event.key!=='Tab'||!dialog)return
      const items=focusable()
      if(!items.length){event.preventDefault();dialog.focus();return}
      const first=items[0];const last=items[items.length-1]
      if(event.shiftKey&&document.activeElement===first){event.preventDefault();last.focus()}
      else if(!event.shiftKey&&document.activeElement===last){event.preventDefault();first.focus()}
    }
    window.addEventListener('keydown',handleKeyDown)
    return()=>{
      window.removeEventListener('keydown',handleKeyDown)
      document.body.style.overflow=previousOverflow
      previousFocus?.focus()
    }
  },[])
  return <div className="modal-backdrop" role="presentation" onMouseDown={event=>event.target===event.currentTarget&&onClose()}><section ref={dialogRef} className="modal" role="dialog" aria-modal="true" aria-label={title} tabIndex={-1}><header><h2>{title}</h2><button className="icon-button" title="关闭" onClick={onClose}><X size={18}/></button></header>{children}</section></div>
}
