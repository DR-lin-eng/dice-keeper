import { readFileSync, writeFileSync, mkdirSync, rmSync, copyFileSync, existsSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import MarkdownIt from 'markdown-it'
import { harbor } from './harbor.mjs'

process.chdir(fileURLToPath(new URL('.', import.meta.url)))
const repo = 'https://github.com/DR-lin-eng/dice-keeper'
const sheet = 'DiceKeeper-COC7-Character-Sheet.xlsx'
const pages = [
  { slug: 'guide', file: 'GUIDE.md', label: '操作指南', description: '从 Docker 和 Windows 便携版安装到 QQ 接入、人物卡、线索管理和 AI 副驾。' },
  { slug: 'commands', file: 'BOT_COMMANDS.md', label: '命令手册', description: '查询掷骰、COC 检定、SAN、车卡、牌堆、线索、群聊记录与权限命令。' },
  { slug: 'library', file: 'LIBRARY_SHARING.md', label: '资料库', description: '在独立部署之间分享夜骰牌堆、检定文案、身份模板、图片和词条。' },
  { slug: 'operations', file: 'operations.md', label: '部署运维', description: '了解夜骰的环境变量、权限、QQ 槽位、备份恢复、升级回退及健康检查。' },
]
const icons = {
  arrow: 'M4 12h16m-6-6 6 6-6 6',
  search: 'M17 10a7 7 0 1 1-14 0 7 7 0 1 1 14 0Zm-2 5 6 6',
  menu: 'M3 6h18M3 12h18M3 18h18',
  close: 'm6 6 12 12M6 18 18 6',
  dice: 'm12 2 10 5v10l-10 5-10-5V7Zm0 0v4m-10 1 10-1 10 1-3 9-7 6-7-6-3-9m3 9L12 6l7 10Z',
  book: 'M12 6Q7 3 2 5v14q5-2 10 1 5-3 10-1V5q-5-2-10 1v14',
  server: 'M3 4h18v6H3zm0 10h18v6H3zM6 7h1m-1 10h1m8-10h3m-3 10h3',
  message: 'M7 16l-4 4v-5a4 4 0 0 1-1-3V8a5 5 0 0 1 5-5h9a5 5 0 0 1 5 5v3a5 5 0 0 1-5 5Zm1-7h.1m3.4 0h.1m3.4 0h.1',
  refresh: 'M20 10a8 8 0 0 0-14-4L4 9m0 0V4m0 5h5m-5 5a8 8 0 0 0 14 4l2-3m0 0v5m0-5h-5',
  copy: 'M8 8h12v13H8ZM4 16V3h12',
  download: 'M12 3v12m-5-5 5 5 5-5M4 16v5h16v-5',
  compass: 'M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0ZM16 7l-2 7-6 3 2-7Z',
  external: 'M14 4h6v6m0-6-9 9m9 1v6H4V4h6',
}
const withIcons = html => html.replace(/\{\{(\w+)\}\}/g, (_, name) => {
  if (!Object.hasOwn(icons, name)) throw new Error('Unknown icon '+name)
  return `<svg class="icon" viewBox="0 0 24 24" aria-hidden="true"><path d="${icons[name]}"/></svg>`
})
const read = name => readFileSync(name, 'utf8')
const output = (name, data) => writeFileSync('dist/'+name, data)
const md = new MarkdownIt({ html:false, linkify:false })
const escape = md.utils.escapeHtml
const search = []
const htmlFiles = new Map()
const navLink = (current, slug, label) => `<a href="${slug}.html"${slug === current ? ' aria-current="page"' : ''}>${label}</a>`
const brand = '<a class="brand" href="index.html"><img src="mark.svg" width="36" height="36" alt="">夜骰<span>Dice Keeper</span></a>'

function layout(slug, title, description, content) {
  const opening = withIcons(`<!doctype html>
<html lang="zh-CN">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>${escape(title)} · 夜骰 Dice Keeper</title>
  <meta name="description" content="${escape(description)}">
  <meta name="theme-color" content="#0a202c">
  <link rel="icon" href="mark.svg" type="image/svg+xml">
  <link rel="stylesheet" href="style.css">
  <script src="app.js" defer></script>
</head>
<body class="${slug === 'index' ? 'home' : 'docs'}" id="top">
<a class="skip" href="#main">跳到正文</a>
<header class="topbar"><div class="wrap top-inner">
  ${brand}
  <nav aria-label="主导航" id="primary-nav">
    ${navLink(slug,'index','首页')}
    ${pages.map(p => navLink(slug,p.slug,p.label)).join('\n')}
    <a class="github" href="${repo}">GitHub {{external}}</a>
  </nav>
  <button class="search" aria-label="搜索文档" aria-keyshortcuts="/" type="button">{{search}}<span>搜索文档</span><kbd>/</kbd></button>
  <button class="nav-toggle" aria-label="切换导航" aria-controls="primary-nav" aria-expanded="false" type="button">{{menu}}</button>
</div></header>`)
  const closing = withIcons(`<footer><div class="wrap">
  ${brand}
  <a href="${repo}/blob/main/LICENSE">AGPL-3.0-or-later</a>
  <a href="${repo}/issues">问题反馈</a>
  <a href="${repo}/blob/main/SECURITY.md">安全反馈</a>
  <a href="#top">回到顶部 ↑</a>
</div></footer>
<dialog id="finder" aria-label="搜索文档">
  <div class="search-head">{{search}}<input autofocus type="search" placeholder="输入命令或关键词，如 .ra、邀请、备份" aria-label="关键词"><button type="button" aria-label="关闭搜索">{{close}}</button></div>
  <p role="status" class="count"></p>
  <div class="hits"></div>
</dialog>
<div role="status" class="toast"></div>
</body>
</html>`)
  htmlFiles.set(slug+'.html', [opening,content,closing].join('\n'))
}

const links = new Map(pages.map(p=>[p.file, p.slug+'.html']))
links.set('../windows/README.md',repo+'/blob/main/windows/README.md')
links.set('../frontend/public/downloads/'+sheet,sheet)
md.renderer.rules.link_open = (tokens,i,options,env,self) => {
  const link = tokens[i]
  const [path,anchor] = link.attrGet('href').split('#')
  if (links.has(path)) link.attrSet('href',links.get(path)+(anchor?'#'+anchor:''))
  return self.renderToken(tokens,i,options)
}
md.renderer.rules.table_open = () => '<div class="table-box" tabindex="0"><table>'
md.renderer.rules.table_close = () => '</table></div>'
const fence = md.renderer.rules.fence
md.renderer.rules.fence = (...args) => `<div class="code-block"><button class="copy-code" type="button" aria-label="复制代码">${withIcons('{{copy}}')} 复制</button>${fence(...args)}</div>`

function renderDoc(page,index) {
  const {file,slug,label,description} = page
  const tokens = md.parse(read('../docs/'+file), {})
  const toc = []
  let section
  let title
  for (const [i,t] of tokens.entries()) {
    if (t.type === 'heading_open') {
      const heading = tokens[i+1].content
      const id = heading.toLowerCase().replace(/\s+/g,'-')
      t.attrSet('id',id)
      if (t.tag === 'h1') title = heading
      else if (t.tag === 'h2') toc.push({heading,id})
      section = {title:heading, page:label, url:slug+'.html#'+id, text:''}
      search.push(section)
    }
    if (section && t.type === 'inline') {
      const plain = t.children.map(child=>child.content).join('').replace(/\s+/g,' ')
      section.text += plain+' '
    }
    if (section && t.type === 'fence') section.text += t.content.replace(/\s+/g,' ')+' '

  }
  const menu = toc.map(({heading,id})=>`<a href="#${escape(id)}">${escape(heading)}</a>`).join('\n')
  const next = pages[index+1] || {slug:'index',label:'返回首页'}
  const prev = pages[index-1] || {slug:'index',label:'首页'}
  const body = md.renderer.render(tokens,md.options,{})
  layout(slug,title,description,`
<main class="wrap book" id="main">
  <aside><details open><summary>本页目录</summary><nav aria-label="本页目录">${menu}</nav></details></aside>
  <article>
    <div class="chapter"><span>0${index+1}</span><i></i>${label}</div>
    ${body}
    <div class="doc-foot"><a href="${repo}/blob/main/docs/${file}">在 GitHub 查看原文 ↗</a><a href="#top">回到顶部 ↑</a></div>
    <nav class="pager" aria-label="相邻页面"><a href="${prev.slug}.html">← ${prev.label}</a><a href="${next.slug}.html">${next.label} →</a></nav>
  </article>
</main>`)
}

// Build from an explicit list. Never publish the repository or the application bundle.
rmSync('dist', { recursive:true, force:true })
mkdirSync('dist')
for (const f of ['style.css','app.js','mark.svg']) copyFileSync(f,'dist/'+f)
copyFileSync('../frontend/public/downloads/'+sheet, 'dist/'+sheet)
output('harbor.svg',harbor())
layout('index','QQ 跑团骰娘与 KP 工作台','自托管的 QQ 跑团骰娘。试掷骰子，查阅命令、安装指南和工作台操作说明。',withIcons(read('index.html')))
pages.forEach(renderDoc)
output('search.json',JSON.stringify(search))
for (const [file,html] of htmlFiles) output(file,html)

// Exercise the relative links as they will resolve under /dice-keeper/.
function checkLink(source,url) {
  if (/^https?:\/\//.test(url)) return
  const [path,raw] = url.split('#')
  const target = path || source
  if (!/^[a-z0-9_.-]+$/i.test(target) || !existsSync('dist/'+target)
    || (raw && !htmlFiles.get(target)?.includes('id="'+decodeURIComponent(raw)+'"'))) {
    throw new Error('Broken link '+source+' -> '+url)
  }
}
for (const [file,html] of htmlFiles) {
  for (const [,url] of html.matchAll(/(?:href|src)="([^"]+)"/g)) checkLink(file,url)
}
for (const entry of search) checkLink('',entry.url)
console.log(`Verified ${htmlFiles.size} pages and ${search.length} search targets.`)
