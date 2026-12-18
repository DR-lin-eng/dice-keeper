const select = selector => document.querySelector(selector)
const toggle = select('.nav-toggle')
const nav = select('#primary-nav')
function openNav(open) {
  toggle.setAttribute('aria-expanded', String(open))
  nav.classList.toggle('open',open)
}
toggle.onclick = () => openNav(!nav.classList.contains('open'))
document.addEventListener('click', e=>{
  if (!toggle.contains(e.target)) openNav(false)
})

const dialog = select('#finder')
const field = dialog.querySelector('input')
const hits = select('.hits')
const statusLine = select('.count')
let entries
function renderResults(){
  if (!entries) return
  const term = field.value.toLowerCase().trim()
  const found = term ? entries.filter(item=>[item.page,item.title,item.text].some(s=>s.toLowerCase().includes(term)))
    .sort((a,b)=>Number(b.title.toLowerCase().includes(term))-Number(a.title.toLowerCase().includes(term)))
    : entries.filter(item=>item.title==='快速开始' || item.title==='Docker 部署' || item.title==='第一次掷骰' || item.title==='同步群与邀请 KP' || item.title==='数据与备份')
  statusLine.textContent = term ? (found.length ? `共 ${found.length} 条结果` : '未找到匹配章节，试试更短的关键词。') : '常用章节'
  hits.replaceChildren()
  for (const item of found) {
    const link = document.createElement('a')
    link.href = item.url
    const title = document.createElement('strong')
    title.textContent = item.page+'  /  '+item.title
    link.append(title)
    if (term) {
      const excerpt = document.createElement('span')
      const start = Math.max(0,item.text.toLowerCase().indexOf(term)-24)
      excerpt.textContent = (start?'…':'')+item.text.slice(start,start+95).trim()+'…'
      link.append(excerpt)
    }
    link.onclick = () => dialog.close()
    hits.append(link)
  }
  hits.scrollTop=0
}
async function showFinder(){
  if (dialog.open) return
  dialog.showModal()
  field.value=''
  field.focus()
  if (!entries) {
    statusLine.textContent='正在加载索引…'
    try {
      const res = await fetch('search.json')
      if (!res.ok) throw new Error()
      entries = await res.json()
    } catch {
      statusLine.textContent='索引暂时不可用，请关闭后重试或使用本页目录。'
      return
    }
  }
  renderResults()
}
select('.search').onclick = showFinder
dialog.querySelector('button').onclick = () => dialog.close()
dialog.addEventListener('click', event=>{ if (event.target===dialog) dialog.close() })
field.oninput=renderResults
field.onkeydown = event=>{
  if (event.key==='Enter') hits.querySelector('a')?.click()
  if (event.key==='ArrowDown') {
    event.preventDefault()
    hits.querySelector('a')?.focus()
  }
}
document.addEventListener('keydown',event=>{
  if (event.key==='Escape') openNav(false)
  if (event.key==='/' && !dialog.open && !event.metaKey && !event.ctrlKey && !event.altKey) {
    event.preventDefault()
    showFinder()
  }
})

const toast = select('.toast')
let hideToast
function notify(message) {
  clearTimeout(hideToast)
  toast.textContent=message
  toast.classList.add('show')
  hideToast=setTimeout(()=>toast.classList.remove('show'),2000)
}
for (const button of document.querySelectorAll('[data-copy],.copy-code')) {
  button.onclick=async()=>{
    const content=button.dataset.copy ?? button.parentElement.querySelector('pre code').textContent.trimEnd()
    try {
      await navigator.clipboard.writeText(content)
      notify(button.dataset.copy?'已复制 '+content:'已复制代码')
    } catch {
      const range=document.createRange()
      range.selectNodeContents(button.dataset.copy?button.querySelector('code'):button.parentElement.querySelector('pre code'))
      window.getSelection().removeAllRanges()
      window.getSelection().addRange(range)
      notify('已选中文本，请手动复制')
    }
  }
}

const outline=select('aside details')
if (outline) {
  const small=matchMedia('(max-width: 820px)')
  const adjust=()=>{outline.open=!small.matches}
  small.addEventListener('change',adjust)
  adjust()
  const links=[...outline.querySelectorAll('a')]
  const headings=links.map(a=>document.getElementById(decodeURIComponent(a.hash.slice(1))))
  function follow(){
    const last=window.innerHeight+window.scrollY>=document.documentElement.scrollHeight-12
    let index=0
    headings.forEach((el,i)=>{if(last||el.getBoundingClientRect().top<155) index=i})
    if (links[index].hasAttribute('aria-current')) return
    for (const link of links) link.removeAttribute('aria-current')
    const active=links[index]
    active.setAttribute('aria-current','location')
    if (!small.matches) {
      const list=active.parentElement
      const r=active.getBoundingClientRect()
      const box=list.getBoundingClientRect()
      if (r.top<box.top || r.bottom>box.bottom) list.scrollTop+=r.top-box.top-40
    }
  }
  outline.addEventListener('click',event=>{if (small.matches && event.target.closest('a')) outline.open=false})
  window.addEventListener('scroll',follow,{passive:true})
  follow()
}

const cast=select('.cast')
if (cast) {
  const presets=[...document.querySelectorAll('.presets button')]
  const hint=select('#roll-hint')
  const roll=select('#roll')
  let selected=0
  function die(sides){
    const buf=new Uint8Array(1)
    do { crypto.getRandomValues(buf) } while(buf[0]>=256-256%sides)
    return buf[0]%sides+1
  }
  function throwDice(){
    if(selected===0){
      const a=die(6),b=die(6)
      roll.value=`${a} + ${b} + 3 = ${a+b+3}`
    } else if (selected===1) {
      roll.value='1d20 = '+die(20)
    } else {
      const n=die(100)
      // COC 7, target 65. Keep thresholds aligned with crates/domain/src/rules.rs.
      const level=n<=5?'大成功':n<=13?'极难成功':n<=32?'困难成功':n<=65?'成功':n===100?'大失败':'失败'
      roll.value=`${n} / 65 · ${level}`
    }
  }
  presets.forEach((button,i)=>button.onclick=()=>{
    selected=i
    presets.forEach(b=>b.setAttribute('aria-pressed',String(b===button)))
    hint.textContent=['两颗六面骰，加上 3','一颗二十面骰','COC 7 · 侦查检定'][i]
    throwDice()
  })
  cast.onclick=throwDice
}
