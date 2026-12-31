import { esc, icon, uid, copy } from './ui.js'
import {
  client, roleName, emptyProject, draftRequest, findDraft, newTab, titleOf, withRequest,
  unsaved, searchProject, updateSnapshot, persist, execute, catalogEntries, canWrite, canExecute,
  moveTab, trimTabs,
} from './state.js'
import { renderRequest, mountRequest, requestPreview, requestMarkdown } from './request.js'
import { renderResponse, mountResponse } from './response.js'
import {
  renderLibrary, mountLibrary, renderResource, mountResource, updateResource, importCurl,
  renderLanding, mountLanding, resourcePreview, beginCreate, showCreateMenu,
} from './library.js'
import { renderAutomation, mountAutomation, openAutomation } from './automation.js'
import { renderAccess, mountAccess } from './access.js'

const $ = (selector, root = document) => root.querySelector(selector)
const root = typeof document !== 'undefined' && $('#app')
const choices = { light: ['sun', '浅色'], dark: ['moon', '深色'], auto: ['monitor', '跟随系统'] }
let theme = 'auto', session, api, ctx, projects, switchId = 0
const colorMode = typeof matchMedia === 'function' && matchMedia('(prefers-color-scheme: dark)')

function applyTheme() {
  document.documentElement.dataset.theme = theme === 'auto' ? colorMode.matches ? 'dark' : 'light' : theme
}

function toast(message, kind = 'info') {
  const text = document.createElement('div')
  text.className = 'toast ' + kind
  text.innerHTML = icon(kind === 'error' ? 'alert' : kind === 'success' ? 'check' : 'info')
  text.append(String(message))
  const parent = [...document.querySelectorAll('dialog[open]')].at(-1) || $('#alerts')
  parent.append(text)
  setTimeout(() => text.remove(), kind === 'error' ? 5500 : 3000)
}

function run(fn) {
  return Promise.resolve().then(fn).catch(err => {
    if (err.status !== 401) toast(err.message, 'error')
  })
}

function modal(title, content) {
  const box = document.createElement('dialog')
  box.className = 'cloud-dialog'
  box.setAttribute('aria-label', title)
  box.innerHTML = `<div class="row"><h2 class="spacer">${esc(title)}</h2>
    <button class="icon-btn" aria-label="关闭">${icon('close')}</button></div>${content}`
  $('.icon-btn', box).onclick = () => box.close()
  box.addEventListener('close', () => box.remove(), { once: true })
  box.onclick = event => {
    const { left, top, right, bottom } = box.getBoundingClientRect()
    if (event.target === box && (event.clientX < left || event.clientY < top || event.clientX > right || event.clientY > bottom)) box.close()
  }
  document.body.append(box)
  box.showModal()
  return box
}

function closeDialogs() {
  document.querySelectorAll('dialog[open]').forEach(box => box.close())
}

export function loginPage({ bootstrap, sso }) {
  return `<main class="center-screen"><form class="login-box col">
    <div class="login-symbol">${icon(bootstrap ? 'shield' : 'cloud', 27)}</div>
    <div><h1>${bootstrap ? '创建管理员账号' : '登录工作台'}</h1>
    <p class="muted">${bootstrap ? '初始化云端服务，随后即可创建项目并添加成员。' : '使用站点账号访问你的云端项目。'}</p></div>
    <label class="col">用户名<input name="username" required autocomplete="username" maxlength="64" autofocus></label>
    <label class="col">密码<input name="password" type="password" required maxlength="256"
      autocomplete="${bootstrap ? 'new-password' : 'current-password'}" placeholder="8 至 256 字节"></label>
    ${bootstrap ? '<label class="col">确认密码<input name="confirm" type="password" required autocomplete="new-password"></label>' : ''}
    <p class="error-text" role="alert"></p>
    <button class="btn primary" type="submit">${bootstrap ? '创建并登录' : '登录'} ${icon('arrow-right')}</button>
    ${!bootstrap && sso ? `<a class="btn" href="/auth/oidc/start">${icon('shield')}使用 SSO 单点登录</a>` : ''}
  </form></main>`
}

function signIn(status) {
  root.onclick = null
  root.innerHTML = loginPage(status)
  const form = $('form', root)
  form.onsubmit = async event => {
    event.preventDefault()
    const error = $('.error-text', form)
    const button = $('button', form)
    const { username, password, confirm } = Object.fromEntries(new FormData(form))
    const length = new TextEncoder().encode(password).length
    if (length < 8 || length > 256 || !password.trim()) {
      error.textContent = '密码须为 8 至 256 字节，不能全为空白'
      return
    }
    if (status.bootstrap && password !== confirm) {
      error.textContent = '两次输入的密码不一致'
      return
    }
    error.textContent = ''
    button.disabled = true
    try {
      await api(status.bootstrap ? '/api/bootstrap' : '/api/login', {
        method: 'POST', body: { username: username.trim(), password },
      })
      form.reset()
      await boot()
    } catch (err) {
      if (status.bootstrap && err.status === 409) return boot()
      error.textContent = err.message
      button.disabled = false
    }
  }
}

async function boot() {
  ++switchId
  closeDialogs()
  ctx?.tabs.forEach(tab => tab.controller?.abort())
  ctx = null
  session = {}
  projects = []
  const active = session
  api = client(active, fetch, () => {
    if (active === session) {
      void boot()
      toast('登录已过期，请重新登录', 'error')
    }
  })
  root.innerHTML = '<main class="center-screen" role="status">正在连接工作台…</main>'
  try {
    const status = await api('/api/status')
    if (status.bootstrap) return signIn(status)
    try {
      Object.assign(active, await api('/api/me'))
    } catch (err) {
      if (err.status === 401) return signIn(status)
      throw err
    }
    projects = (await api('/api/projects')).projects
    if (active !== session) return
    await switchProject(projects[0]?.id)
  } catch (err) {
    if (active !== session) return
    root.innerHTML = `<main class="center-screen"><div class="login-box col"><h2>暂时无法连接工作台</h2>
      <p>${esc(err.message)}</p><button class="btn primary">重试</button></div></main>`
    $('button', root).onclick = boot
  }
}

function canLeave() {
  if (ctx?.saving) {
    toast('正在同步，请稍候')
    return false
  }
  return !ctx || (!unsaved(ctx) && !ctx.conflict) || confirm('当前项目有尚未保存的变更，确定放弃并离开吗？')
}

async function switchProject(id, snapshot = null, force = false) {
  if (!force && !canLeave()) return
  const token = ++switchId
  const data = snapshot || (id && await api('/api/projects/' + id))
  if (token !== switchId) return
  closeDialogs()
  ctx?.tabs.forEach(tab => tab.controller?.abort())
  ctx = context(session, api, data)
  if (data) {
    remember(ctx.meta)
    const first = ctx.project.requests[0] || ctx.project.documents[0]
    if (first) return ctx.open(ctx.project.requests.length ? 'request' : 'document', first.id)
  }
  ctx.redraw()
}

function remember(meta) {
  const i = projects.findIndex(item => item.id === meta.id)
  if (i < 0) projects.unshift(meta)
  else projects[i] = meta
}

export function context(login, call, snapshot) {
  const c = {
    user: login.user, origins: login.allowed_origins || [], api: call,
    page: 'api', meta: null, project: null, tabs: [], active: null, history: [], replay: null,
    library: {}, automation: {}, access: {}, book: { module: '*', query: '' }, sideHidden: false, split: 49,
    get cloudId() { return c.meta?.id },
    get readonly() { return !canWrite(c.meta?.role) },
    get canRun() { return canExecute(c.meta?.role) },
    get tab() { return c.page === 'history' ? c.replay : c.active },
    get request() { return c.tab?.kind === 'request' ? c.tab.draft : null },
    get sent() { return c.tab?.sent },
    get response() { return c.tab?.response },
    get running() { return !!c.tab?.controller },
    get preview() { return c.tab?.preview },
    get editor() { return c.tab?.editor },
    isCurrent() { return ctx === c },
    redraw() { if (ctx === c) draw(c) },
    toast(message, kind) { if (ctx === c) toast(message, kind) },
    dirty() {
      if (!c.tab || c.readonly) return
      c.tab.dirty = true
      if (c === ctx) {
        const active = $('.draft-tab.selected [data-tab]', root)
        if (active) {
          $('i', active).hidden = false
          const name = titleOf(c.tab)
          if (name !== active.title) {
            active.title = name
            $('.truncate', active).textContent = name
          }
          const method = $('b', active)
          if (method && method.dataset.method !== c.request.method) {
            method.dataset.method = method.textContent = c.request.method
          }
        }
      }
    },
    open(kind, id) {
      if (['scene', 'data', 'suite'].includes(kind)) {
        if (openAutomation(c, kind, id)) {
          c.page = 'automation'
          c.redraw()
        }
        return
      }
      const existing = c.tabs.find(tab => tab.kind === kind && tab.id === id)
      if (existing) return selectTab(c, existing)
      const draft = findDraft(c.project, kind, id)
      if (draft) selectTab(c, newTab(kind, id, draft))
    },
    newRequest(partial = {}) {
      if (c.readonly) return
      const draft = draftRequest(partial)
      const tab = newTab('request', draft.id, draft, !!(draft.url || draft.body))
      if (draft.body) tab.editor.tab = 'body'
      selectTab(c, tab)
    },
    importCurl(text = '') { if (!c.readonly) importCurl(c, text, c.active?.draft.module_id) },
    closeResource(tab) { closeTab(c, tab, true) },
    send() { if (c.request && c.page === 'api') return run(() => execute(c, c.tab)) },
    cancel() { c.tab?.controller?.abort() },
    saveRequest() { return run(() => saveTab(c)) },
    saveResource() { return saveTab(c) },
    async save(project) {
      if (c !== ctx) throw new Error('项目已切换，请重新打开')
      try {
        await persist(c, project)
        remember(c.meta)
        const version = $('#version', root)
        if (version) version.textContent = 'v' + c.meta.version
      } catch (err) {
        if (err.status === 409 && ctx === c) conflictDialog(c)
        throw err
      }
    },
    async restore(project) {
      if (!canLeave()) throw new Error('已保留当前编辑内容')
      await c.save(project)
      if (ctx === c) {
        await switchProject(c.cloudId, { ...c.meta, project: c.project }, true)
        toast('已恢复为新版本 v' + c.meta.version, 'success')
      }
    },
  }
  if (snapshot) updateSnapshot(c, snapshot)
  return c
}

function selectTab(c, tab) {
  c.page = 'api'
  if (!c.tabs.includes(tab)) c.tabs.push(tab)
  c.active = tab
  c.redraw()
}

function closeTab(c, tab, force = false) {
  if (!force && tab.dirty && !confirm('放弃「' + titleOf(tab) + '」的未保存修改？')) return
  tab.controller?.abort()
  const i = c.tabs.indexOf(tab)
  if (i < 0) return
  c.tabs.splice(i, 1)
  if (c.active === tab) c.active = c.tabs[i] || c.tabs.at(-1) || null
  c.redraw()
}

async function saveTab(c) {
  const { tab } = c
  if (!tab || c.readonly || c.page !== 'api') return
  const original = JSON.stringify(tab.draft)
  const next = tab.kind === 'request' ? withRequest(c.project, tab.draft) : updateResource(c.project, tab, c.tabs)
  const key = tab.kind === 'model' ? tab.draft.name.trim() : tab.id
  await c.save(next)
  tab.id = key
  if (original === JSON.stringify(tab.draft)) {
    const saved = findDraft(c.project, tab.kind, key)
    if (!saved) throw new Error('该资源未写入云端，请检查分享限制')
    tab.draft = saved
    tab.dirty = false
  }
  c.redraw()
  c.toast('已保存到 v' + c.meta.version, 'success')
}

function conflictDialog(c) {
  if (!c.conflict) return
  const old = c.conflict
  const box = modal('云端已有新版本', `<div class="col"><p>本次编辑基于 v${esc(old.version)}，未覆盖其他成员的修改。</p>
    <p class="muted">可将本次提交另存为独立项目，或放弃本地变更并重新加载。其他标签的草稿不会写入副本。</p>
    <button class="btn primary" data-fork>${icon('copy')}本次提交另存副本</button>
    <button class="btn" data-reload>${icon('refresh')}加载云端最新版</button></div>`)
  const marker = $('#version')
  if (marker) {
    marker.textContent = '版本冲突'
    marker.classList.add('conflict')
  }
  $('[data-reload]', box).onclick = () => run(() => switchProject(c.cloudId))
  $('[data-fork]', box).onclick = event => {
    const button = event.currentTarget
    button.disabled = true
    run(async () => {
      const project = { ...old.project, id: uid(), name: old.project.name + ' · 副本' }
      const data = await c.api('/api/projects', { method: 'POST', body: { project } })
      if (c !== ctx) return
      remember({ id: data.id, name: data.name, role: data.role, version: data.version })
      box.close()
      closeDialogs()
      c.toast('已另存为「' + data.name + '」，可在项目列表打开。当前草稿已保留。', 'success')
    }).finally(() => { button.disabled = false })
  }
}

function projectChooser(c) {
  const box = modal('切换项目', `<div class="cloud-list" role="list"></div>
    <button class="btn primary" id="create-project">${icon('plus')}新建项目</button>`)
  $('#create-project', box).onclick = () => { box.close(); createProject() }
  const list = $('.cloud-list', box)
  function show() {
    list.innerHTML = projects.map((item, i) => `<button class="row ${item.id === c.cloudId ? 'selected' : ''}" data-index="${i}">
      ${icon('box')}<span class="truncate spacer">${esc(item.name)}</span><small>${roleName[item.role]} · v${esc(item.version)}</small>
      ${item.id === c.cloudId ? icon('check') : ''}</button>`).join('') || '<p class="muted">暂无可访问的项目</p>'
  }
  show()
  list.onclick = event => {
    const button = event.target.closest('[data-index]')
    if (!button) return
    const project = projects[button.dataset.index]
    if (project.id === c.cloudId && project.version === c.meta.version && project.role === c.meta.role) return box.close()
    run(() => switchProject(project.id))
  }
  run(async () => {
    const res = await c.api('/api/projects')
    if (ctx !== c || !box.open) return
    projects = res.projects
    show()
  })
}

function createProject() {
  const box = modal('新建云端项目', `<form class="col">
    <label class="col">项目名称<input name="name" autofocus required maxlength="256" placeholder="例如，商品服务"></label>
    <label class="col">项目简介<textarea rows="3" name="description" placeholder="可选"></textarea></label>
    <p class="muted">创建后仅你可以访问。可在「项目设置」中添加成员。</p>
    <p role="alert" class="error-text"></p><button class="btn primary">创建项目</button></form>`)
  const form = $('form', box)
  form.onsubmit = async event => {
    event.preventDefault()
    if (!canLeave()) return
    $('button', form).disabled = true
    try {
      const { name, description } = Object.fromEntries(new FormData(form))
      const data = await api('/api/projects', { method: 'POST', body: { project: emptyProject(name, description) } })
      if (box.open) await switchProject(data.id, data, true)
    } catch (err) {
      $('.error-text', form).textContent = err.message
      $('button', form).disabled = false
    }
  }
}

function search(c) {
  const box = modal('搜索项目资源', `<div class="col"><input type="search" autofocus placeholder="接口、路径、文档、模型或测试" aria-label="搜索项目">
    <div class="cloud-list"></div></div>`)
  const list = $('.cloud-list', box)
  const field = $('input', box)
  let results
  function refresh() {
    results = searchProject(c.project, field.value)
    list.innerHTML = results.map((item, index) => `<button class="row" data-index="${index}"><small>${esc(item.tag)}</small>
      <strong class="truncate">${esc(item.name)}</strong><span class="spacer"></span><small class="truncate">${esc(item.hint)}</small></button>`).join('')
      || '<p class="muted">没有匹配的项目资源</p>'
  }
  refresh()
  field.oninput = refresh
  field.onkeydown = event => {
    if (event.isComposing) return
    if (event.key === 'Enter') $('button', list)?.click()
    if (event.key === 'ArrowDown') {
      event.preventDefault()
      $('button', list)?.focus()
    }
  }
  list.onkeydown = event => {
    if (event.isComposing || !['ArrowUp', 'ArrowDown', 'Home', 'End'].includes(event.key)) return
    event.preventDefault()
    const row = event.target.closest('[data-index]')
    if (event.key === 'ArrowUp') (row.previousElementSibling || field).focus()
    if (event.key === 'ArrowDown') row.nextElementSibling?.focus()
    if (event.key === 'Home') list.firstElementChild.focus()
    if (event.key === 'End') list.lastElementChild.focus()
  }
  list.onclick = event => {
    const button = event.target.closest('[data-index]')
    if (button) {
      const { kind, id } = results[button.dataset.index]
      box.close()
      c.open(kind, id)
    }
  }
}

const projectPages = ['basic', 'members', 'versions', 'projectAudit']
const globalPages = ['appearance', 'pairing', 'users', 'siteAudit']
const nav = {
  api: ['api', '接口管理'], automation: ['test', '自动化测试'],
  docs: ['book', '项目文档'], history: ['history', '请求历史'],
  basic: ['sliders', '项目设置'], appearance: ['settings', '全局设置'],
}

function navigation(c) {
  const active = projectPages.includes(c.page) ? 'basic' : globalPages.includes(c.page) ? 'appearance' : c.page
  return `<nav class="rail" aria-label="工作区">${Object.entries(nav).map(([id, [glyph, title]]) =>
    `${id === 'appearance' ? '<div class="spacer"></div>' : ''}<button data-page="${id}" title="${title}" aria-label="${title}"
    ${active === id ? 'class="selected" aria-current="page"' : ''} ${!c.meta && !['api', 'appearance'].includes(id) ? 'disabled' : ''}>
    ${icon(glyph, 22)}${title}</button>`).join('')}</nav>`
}

function header(c) {
  return `<header class="topbar">
    <div class="row">
      <button class="project-name" data-act="projects" title="切换项目">${icon('box', 17)}
        <span class="truncate">${esc(c.meta?.name || '我的项目')}</span>${icon('chevron-down', 13)}</button>
      ${c.meta ? `<button class="icon-btn" data-act="refresh" title="重新加载云端项目" aria-label="重新加载云端项目">${icon('refresh', 14)}</button>` : ''}
    </div>
    ${c.meta ? `<button class="btn top-search" data-act="search" aria-label="搜索项目资源">${icon('search', 15)}
      <span class="spacer">搜索项目资源</span><kbd>${/Mac/.test(globalThis.navigator?.platform) ? '⌘ K' : 'Ctrl K'}</kbd></button>` : '<div></div>'}
    <div class="row who">
      ${!c.readonly ? `<button class="btn" data-act="quick" title="快捷请求" aria-label="快捷请求">${icon('bolt', 15)}<span>快捷请求</span></button>
        <button class="btn" data-act="curl" title="导入 cURL" aria-label="导入 cURL">${icon('terminal', 15)}<span>导入 cURL</span></button>` : ''}
      ${c.meta ? `<button class="btn" data-act="origins" title="线上调试范围" aria-label="线上调试范围">${icon('globe', 15)}<span>线上调试</span></button>` : ''}
      <button class="avatar" title="${esc(c.user.username)}" aria-label="账号与设置" data-page="appearance">${esc(Array.from(c.user.username)[0]?.toUpperCase())}</button>
    </div></header>`
}

function status(c) {
  return `<footer class="row status-line">
    <button class="row" data-page="versions" title="查看版本历史">${icon('cloud', 15)} ${roleName[c.meta.role]} <span id="version" class="${c.conflict ? 'conflict' : ''}">
      ${c.conflict ? '版本冲突' : 'v' + esc(c.meta.version)}</span></button><div class="spacer"></div>
    <button class="row aux" data-act="origins">${icon('shield', 14)} ${c.origins.length ? c.origins.length + ' 个允许的来源' : '未配置线上来源'}</button>
    <button class="row" data-page="history">${icon('history', 14)}请求历史</button></footer>`
}

function tabs(c) {
  return `<div class="tabs">
    <button class="icon-btn" data-act="sidebar" title="显示或隐藏侧栏" aria-label="显示或隐藏侧栏">${icon('menu', 16)}</button>
    <div class="tabs-track">${c.tabs.map((tab, i) => `<div class="draft-tab ${c.active === tab ? 'selected' : ''}" data-position="${i}" draggable="true">
      <button class="row" data-tab="${i}" title="${esc(titleOf(tab))}" aria-current="${tab === c.active}" aria-keyshortcuts="Shift+F10">
        ${tab.kind === 'request' ? `<b data-method="${esc(tab.draft.method)}">${esc(tab.draft.method)}</b>` : icon(tab.kind === 'model' ? 'box' : 'file', 14)}
        <span class="truncate">${esc(titleOf(tab))}</span>
        <i title="尚未保存" ${tab.dirty ? '' : 'hidden'}></i></button>
      <button class="icon-btn" data-close="${i}" aria-label="关闭标签">${icon('close', 12)}</button></div>`).join('')}</div>
    ${!c.readonly ? `<button class="icon-btn" data-act="new" title="新建" aria-label="新建资源菜单" aria-haspopup="dialog">${icon('plus', 17)}</button>` : ''}
    <div class="spacer"></div>
    ${!c.readonly && c.request ? `<button class="icon-btn" data-act="more" aria-label="请求操作" title="请求操作">${icon('more')}</button>` : ''}
  </div>`
}

function blank(title, text, glyph, actions = []) {
  return `<div class="sheet-empty"><div class="panel-mark">${icon(glyph, 26)}</div><h2>${title}</h2>
    <p class="muted">${text}</p><div class="row">${actions.map(([action, symbol, label], i) =>
    `<button class="btn ${i === 0 ? 'primary' : ''}" data-act="${action}">${icon(symbol)}${label}</button>`).join('')}</div></div>`
}

function apiView(c) {
  let panel
  if (c.request) {
    panel = `<div class="panel-root" id="request-pane">${renderRequest(c)}</div>
      ${['doc', 'design'].includes(c.editor.mode) ? '' : `<div id="split-handle" tabindex="0" role="separator" aria-orientation="horizontal"
       aria-valuenow="${c.split}" aria-label="调整响应区高度"></div><div class="panel-root" id="response-pane">${renderResponse(c)}</div>`}`
  } else if (c.tab) panel = `<div class="panel-root" id="resource-pane">${renderResource(c)}</div>`
  else panel = `<div id="landing" class="panel-root">${renderLanding(c)}</div>`
  return `<aside class="side" id="library">${renderLibrary(c)}</aside>
    <main class="main-pane">${tabs(c)}<div id="split" class="panel-root" style="--split:${c.split}%">${panel}</div>${status(c)}</main>`
}

function historyView(c) {
  const side = `<aside class="side settings-side"><h2>请求历史</h2><div class="muted">仅保留本次打开项目期间的请求</div>
    <div class="cloud-list">${c.history.map((item, i) => `<button data-replay="${i}" class="${item.response === c.response ? 'selected' : ''}">
      <div class="row"><b>${esc(item.request.method)}</b><span class="truncate">${esc(item.request.name || item.request.url.split('?')[0])}</span></div>
      <small>${new Date(item.created).toLocaleTimeString()} · ${esc(item.response.status || '未完成')} · ${esc(item.response.elapsed_ms ?? '—')} ms</small></button>`).join('')}</div>
      <div class="spacer"></div>${c.history.length ? '<button class="btn" data-act="clear-history">清空历史</button>' : ''}</aside>`
  const detail = c.replay ? `<div class="tabs"><b>${esc(c.sent.method)}</b><span class="truncate spacer">${esc(c.sent.url)}</span>
    ${c.readonly ? '' : `<button class="btn small" data-act="repeat">${icon('edit', 14)}作为新请求打开</button>`}</div>
    <div class="panel-root" id="response-pane">${renderResponse(c)}</div>` :
    blank('暂无请求历史', '发送请求后可在这里回看响应和耗时。', 'history', [['api', 'api', '返回接口管理']])
  return side + `<main class="main-pane">${detail}</main>`
}

function replay(c, item) {
  c.replay = item ? { ...newTab('request', item.request.id, item.request), sent: item.request,
    response: item.response, preview: item.preview ??= { version: item.version } } : null
}

function preferences(c) {
  const local = projectPages.includes(c.page)
  const routes = local ? [
    ['basic', 'sliders', '基本设置'], ['members', 'users', '项目成员'], ['versions', 'history', '版本历史'],
    ...(c.meta?.role === 'owner' ? [['projectAudit', 'shield', '项目审计']] : []),
  ] : [
    ['appearance', 'sun', '外观与账号'], ['pairing', 'monitor', '桌面配对'],
    ...(c.user.admin ? [['users', 'users', '用户管理'], ['siteAudit', 'shield', '站点审计']] : []),
  ]
  let detail
  if (c.page === 'basic') detail = `<div class="col pref-detail"><h2>基本设置</h2>
      <form class="col card pref-form"><h3>项目信息</h3>
      <label class="col">项目名称<input name="name" maxlength="256" required value="${esc(c.meta.name)}" ${c.readonly ? 'readonly' : ''}></label>
      <label class="col">简介<textarea name="description" rows="4" ${c.readonly ? 'readonly' : ''}>${esc(c.project.description)}</textarea></label>
      <div class="row"><span class="muted spacer">修改会同步给所有成员</span>${c.readonly ? '' : '<button class="btn primary">保存更改</button>'}</div></form>
      <section class="col card">
      <div class="row pref-line"><span class="label">云端项目 ID</span><code class="spacer">${esc(c.cloudId)}</code>
      <button data-act="copy-id" class="btn small">${icon('copy', 14)}复制</button></div>
      <div class="row pref-line"><span class="label">我的角色</span>${roleName[c.meta.role]}<div class="spacer"></div><button class="btn small" data-page="members">查看成员</button></div>
      <div class="row pref-line"><span class="label">当前版本</span>v${esc(c.meta.version)}<div class="spacer"></div><button class="btn small" data-page="versions">版本历史</button></div></section>
      <section class="col card"><h3>线上调试范围</h3>${originDetail(c)}</section></div>`
  else if (c.page === 'appearance') detail = `<div class="col pref-detail"><h2>外观与账号</h2>
      <section class="col card"><h3>主题</h3><div class="row pref-line">
      ${Object.entries(choices).map(([id, [glyph, title]]) => `<button class="btn ${theme === id ? 'picked' : ''}" aria-pressed="${theme === id}" data-theme-choice="${id}">${icon(glyph)}${title}</button>`).join('')}
      </div></section><section class="col card"><h3>当前账号</h3>
      <div class="row pref-line">${icon('user')}<strong class="truncate">${esc(c.user.username)}</strong><span class="muted spacer">${c.user.admin ? '站点管理员' : '普通用户'}</span>
        <button class="btn danger" data-act="logout">${icon('logout')}退出登录</button></div>
      <div class="row pref-line"><span class="label">服务地址</span><code>${esc(globalThis.location?.origin)}</code></div></section></div>`
  else if (c.page === 'pairing') detail = `<div class="col pref-detail"><h2>桌面配对</h2>
      <section class="col card"><h3>在桌面端登录此账号</h3>
      <p>在桌面端打开云端设置，填写服务地址和配对码。配对成功后，可手动选择项目进行同步。</p>
      <div class="row pref-line"><span class="label">服务地址</span><code>${esc(globalThis.location?.origin)}</code></div>
      <div class="row pref-line"><p class="muted spacer">仅供本人使用。配对码仅可使用一次，有效期 5 分钟。</p>
      <button class="btn primary" data-act="pair">${icon('link')}生成配对码</button></div></section></div>`
  else detail = renderAccess(c, c.page)
  return `<aside class="side settings-side"><h2>${local ? '项目设置' : '全局设置'}</h2><h3>${local ? '通用设置' : '个人设置'}</h3>
    ${routes.map(([id, glyph, title]) => `${id === 'users' ? '<h3>站点设置</h3>' : ''}
      <button class="row ${c.page === id ? 'selected' : ''}" data-page="${id}">${icon(glyph)}${title}</button>`).join('')}</aside>
    <main class="main-pane setting-content">${detail}</main>`
}

function originDetail(c) {
  return `<div class="col">${c.origins.length ? '<p>允许调试以下公网来源</p>' +
    c.origins.map(origin => `<code>${esc(origin)}</code>`).join('') :
    '<p>尚未配置允许的公网来源。请联系管理员设置 <code>APIKIT_ONLINE_ORIGINS</code>。</p>'}
    <p class="muted">网页调试经服务端执行，禁止本机地址、内网和本地文件。项目不会同步桌面环境、请求历史与报告。</p></div>`
}

export function layout(c) {
  let view
  if (globalPages.includes(c.page) || projectPages.includes(c.page)) view = preferences(c)
  else if (!c.meta) view = `<main class="main-pane">${blank('创建第一个项目', '或联系项目所有者，将你的账号添加为成员。', 'layers',
    [['create', 'plus', '新建项目'], ['projects', 'refresh', '刷新项目列表']])}</main>`
  else if (c.page === 'automation') view = renderAutomation(c)
  else if (c.page === 'docs') view = documentsView(c)
  else if (c.page === 'history') view = historyView(c)
  else view = apiView(c)
  return `${header(c)}<div class="workspace">${navigation(c)}<div class="stage ${c.sideHidden && c.page === 'api' ? 'hide-side' : ''}">${view}</div></div>`
}

function draw(c) {
  document.title = c.meta?.name || '接口工作台'
  root.innerHTML = layout(c)
  if (c.page !== c.lastPage) $('.stage', root).classList.add('page-enter')
  else if (c.page === 'api' && c.active !== c.lastTab) $('#split', root)?.classList.add('tab-enter')
  c.lastPage = c.page
  c.lastTab = c.active
  root.onclick = event => dispatch(event, c)
  if ($('#library', root)) {
    mountLibrary($('#library', root), c)
    mountTabs(c, $('.tabs-track', root))
    $('.draft-tab.selected', root)?.scrollIntoView({ block: 'nearest', inline: 'nearest' })
  }
  if ($('#landing', root)) mountLanding($('#landing', root), c)
  if (c.page === 'docs') mountDocuments(c)
  if ($('#request-pane', root)) mountRequest($('#request-pane', root), c)
  if ($('#resource-pane', root)) mountResource($('#resource-pane', root), c)
  if ($('#response-pane', root)) mountResponse($('#response-pane', root), c)
  if ($('#split-handle', root)) mountSplitter(c)
  if (c.page === 'automation') mountAutomation($('.stage', root), c)
  if (['members', 'versions', 'users', 'projectAudit', 'siteAudit'].includes(c.page)) mountAccess($('.setting-content', root), c, c.page)
  const form = $('.pref-form', root)
  if (form) form.onsubmit = event => {
    event.preventDefault()
    run(async () => {
      const { name, description } = Object.fromEntries(new FormData(form))
      if (!name.trim()) throw new Error('请填写项目名称')
      await c.save({ ...c.project, name: name.trim(), description: description.trim() })
      c.redraw()
      c.toast('项目信息已更新', 'success')
    })
  }
}

function mountTabs(c, track) {
  let source, marker, boundary
  const target = event => event.target.closest('[data-position]')
  const reset = () => {
    source?.classList.remove('tab-dragging')
    marker?.removeAttribute('data-drop')
    source = marker = boundary = null
  }
  const move = (tab, to) => {
    if (moveTab(c, tab, to)) {
      c.redraw()
      $(`[data-tab="${c.tabs.indexOf(tab)}"]`, root)?.focus()
    }
  }
  track.ondragstart = event => {
    source = target(event)
    if (!source) return
    event.dataTransfer.effectAllowed = 'move'
    event.dataTransfer.setData('application/x-apikit-tab', source.dataset.position)
    source.classList.add('tab-dragging')
  }
  track.ondragover = event => {
    if (!source) return
    event.preventDefault()
    const strip = track.getBoundingClientRect()
    if (event.clientX < strip.left + 22) track.scrollLeft -= 22
    if (event.clientX > strip.right - 22) track.scrollLeft += 22
    const node = target(event)
    if (!node) return
    const rect = node.getBoundingClientRect()
    const after = event.clientX >= rect.left + rect.width / 2
    marker?.removeAttribute('data-drop')
    marker = node
    boundary = Number(node.dataset.position) + Number(after)
    if (marker !== source) marker.dataset.drop = after ? 'right' : 'left'
  }
  track.ondragend = reset
  track.ondrop = event => {
    if (!source) return
    event.preventDefault()
    const tab = c.tabs[source.dataset.position]
    const to = boundary
    reset()
    if (to != null) move(tab, to)
  }
  const options = (event, keyboard) => {
    const node = target(event)
    if (!node) return
    event.preventDefault()
    const i = Number(node.dataset.position)
    const tab = c.tabs[i]
    const count = c.tabs.length
    const items = [
      ['left', 'chevron-left', '移到最左侧', i === 0],
      ['right', 'chevron-right', '移到最右侧', i === count - 1],
      ['close', 'close', '关闭标签'],
      ['others', 'layers', '关闭其他标签', count < 2],
      ['following', 'arrow-right', '关闭右侧标签', i === count - 1],
    ]
    const menu = document.createElement('dialog')
    menu.className = 'tab-menu'
    menu.setAttribute('aria-label', titleOf(tab) + ' · 标签操作')
    menu.innerHTML = items.map(([id, glyph, label, disabled]) =>
      `<button class="row" data-command="${id}" ${disabled ? 'disabled' : ''}>${icon(glyph, 15)}${label}</button>`).join('')
    menu.onclose = () => menu.remove()
    menu.onclick = event => {
      const id = event.target.closest('button')?.dataset.command
      menu.close()
      if (!id || c !== ctx || !c.tabs.includes(tab)) return
      if (id === 'close') return closeTab(c, tab)
      if (id === 'left' || id === 'right') return move(tab, id === 'left' ? 0 : count)
      const kept = trimTabs(c, tab, id === 'following')
      c.redraw()
      if (kept) c.toast(`已保留 ${kept} 个未保存或正在运行的标签`)
    }
    menu.onkeydown = event => {
      if (!['ArrowUp', 'ArrowDown'].includes(event.key)) return
      event.preventDefault()
      const buttons = [...menu.querySelectorAll('button:enabled')]
      const current = buttons.indexOf(event.target)
      buttons[(current + buttons.length + (event.key === 'ArrowUp' ? -1 : 1)) % buttons.length].focus()
    }
    document.body.append(menu)
    const rect = node.getBoundingClientRect()
    menu.showModal()
    menu.style.left = Math.max(8, Math.min(keyboard ? rect.left : event.clientX, innerWidth - menu.offsetWidth - 8)) + 'px'
    menu.style.top = Math.max(8, Math.min(keyboard ? rect.bottom : event.clientY, innerHeight - menu.offsetHeight - 8)) + 'px'
  }
  track.oncontextmenu = event => options(event, false)
  track.onkeydown = event => {
    if (event.shiftKey && event.key === 'F10') options(event, true)
  }
}

function mountSplitter(c) {
  const split = $('#split', root)
  const handle = $('#split-handle', root)
  function move(value) {
    c.split = Math.round(Math.max(15, Math.min(85, value)))
    split.style.setProperty('--split', c.split + '%')
    handle.setAttribute('aria-valuenow', c.split)
  }
  handle.onpointerdown = event => handle.setPointerCapture(event.pointerId)
  handle.onpointermove = event => {
    if (!handle.hasPointerCapture(event.pointerId)) return
    const { top, height } = split.getBoundingClientRect()
    move(100 * (event.clientY - top) / height)
  }
  handle.ondblclick = () => move(49)
  handle.onkeydown = event => {
    if (event.key === 'ArrowUp') move(c.split - 5)
    if (event.key === 'ArrowDown') move(c.split + 5)
  }
}

function requestActions(c) {
  const { tab, request } = c
  const original = c.project.requests.find(r => r.id === request.id)
  const box = modal('请求操作', `<div class="col">
    <button class="btn" data-duplicate>${icon('copy')}复制为新请求</button>
    <button class="btn" data-convert>${icon(request.quick ? 'api' : 'bolt')}${request.quick ? '转为 HTTP 接口' : '转为快捷请求'}</button>
    ${original ? `<button class="btn danger" data-remove>${icon('trash')}删除已保存的请求</button>` : ''}</div>`)
  $('[data-duplicate]', box).onclick = () => {
    box.close()
    c.newRequest({ ...request, name: titleOf(tab) + ' · 副本' })
  }
  $('[data-convert]', box).onclick = () => {
    request.quick = !request.quick
    if (request.quick) request.folder = ''
    box.close()
    c.dirty()
    c.redraw()
  }
  if (original) $('[data-remove]', box).onclick = () => run(async () => {
    if (c.project.scenarios.some(s => s.steps.includes(request.id)) ||
      c.automation.tabs?.some(t => t.draft?.steps?.includes(request.id))) {
      throw new Error('测试场景仍在引用此请求，请先移除关联步骤')
    }
    if (!confirm('确定删除「' + original.name + '」及当前标签中的编辑内容？')) return
    const project = structuredClone(c.project)
    project.requests = project.requests.filter(item => item.id !== original.id)
    await c.save(project)
    box.close()
    c.closeResource(tab)
  })
}

async function pairing(c) {
  const data = await c.api('/api/pair', { method: 'POST' })
  if (c !== ctx || c.page !== 'pairing') return
  const box = modal('桌面配对码', `<div class="col">
    <code class="pair-code">${esc(data.code)}</code><p class="muted">5 分钟内有效，请勿向他人分享。</p>
    <button class="btn primary" data-copy>${icon('copy')}复制配对码</button></div>`)
  $('[data-copy]', box).onclick = () => run(async () => {
    await copy(data.code)
    toast('配对码已复制', 'success')
  })
  const timeout = setTimeout(() => box.close(), data.expires_in * 1000)
  box.addEventListener('close', () => clearTimeout(timeout), { once: true })
}

function dispatch(event, c) {
  const button = event.target.closest('button')
  if (!button || button.disabled || !root.contains(button)) return
  const d = button.dataset
  if (d.page) {
    if (d.page === 'versions' && c.conflict && button.closest('.status-line')) return conflictDialog(c)
    if (d.page === 'history') replay(c, c.history[0])
    c.page = d.page
    c.redraw()
  } else if (d.tab != null) selectTab(c, c.tabs[Number(d.tab)])
  else if (d.close != null) closeTab(c, c.tabs[Number(d.close)])
  else if (d.replay != null) {
    replay(c, c.history[Number(d.replay)])
    c.redraw()
  } else if (d.themeChoice) {
    theme = d.themeChoice
    try { localStorage.setItem('appearance', theme) } catch { /* Session-only preference. */ }
    applyTheme()
    c.redraw()
  } else if (d.act) run(async () => {
    switch (d.act) {
      case 'search': return search(c)
      case 'projects': return projectChooser(c)
      case 'create': return createProject()
      case 'refresh': return c.conflict ? conflictDialog(c) : switchProject(c.cloudId)
      case 'new': return showCreateMenu(c, button, c.active?.draft.module_id)
      case 'quick': return c.newRequest({ module_id: c.active?.draft.module_id || '', quick: true })
      case 'curl': return c.importCurl()
      case 'more': return requestActions(c)
      case 'pair': return pairing(c)
      case 'origins': return modal('线上调试范围', originDetail(c))
      case 'repeat': return c.newRequest(c.sent)
      case 'clear-history':
        c.history = []
        c.replay = null
        return c.redraw()
      case 'api':
        c.page = 'api'
        return c.redraw()
      case 'sidebar':
        c.sideHidden = !c.sideHidden
        return c.redraw()
      case 'copy-id':
        await copy(c.cloudId)
        return c.toast('已复制项目 ID', 'success')
      case 'logout':
        if (!canLeave()) return
        await c.api('/api/logout', { method: 'POST' })
        return boot()
    }
  })
}

function handleKeys(event) {
  if (!ctx?.meta || event.defaultPrevented || event.isComposing || !(event.metaKey || event.ctrlKey) || $('dialog[open]')) return
  const key = event.key.toLowerCase()
  if (key === 'k') {
    event.preventDefault()
    search(ctx)
  } else if (key === 'i' && !event.shiftKey && !ctx.readonly) {
    event.preventDefault()
    ctx.importCurl()
  } else if ((key === 's' && !ctx.readonly) || (key === 'enter' && ctx.canRun)) {
    if (ctx.page === 'automation') {
      event.preventDefault()
      $(key === 's' ? '[data-au="save"]' : '[data-au="run"]', root)?.click()
    } else if (ctx.page === 'api' && ctx.tab) {
      event.preventDefault()
      if (key === 's') run(() => saveTab(ctx))
      else if (ctx.request) {
        ctx.editor.mode = 'debug'
        ctx.send()
      }
    }
  }
}

if (root) {
  try {
    const saved = localStorage.getItem('appearance')
    if (Object.hasOwn(choices, saved)) theme = saved
  } catch { /* Browsers may disable persistent storage. */ }
  applyTheme()
  colorMode.addEventListener('change', applyTheme)
  window.addEventListener('beforeunload', event => {
    if (ctx && (unsaved(ctx) || ctx.conflict || ctx.saving)) {
      event.preventDefault()
      event.returnValue = ''
    }
  })
  document.addEventListener('keydown', handleKeys)
  void boot()
}

const catalogKinds = {
  document: ['file', 'Markdown 文档', '编辑文档'],
  request: ['api', '接口', '调试接口'],
  model: ['box', '数据模型', '编辑模型'],
}

function documentList(c, rows, selected) {
  if (!rows.length) return `<p class="muted">${c.book.query ? '没有匹配的文档' : '当前模块暂无文档'}</p>`
  return Object.entries(catalogKinds).map(([kind, [glyph, title]]) => {
    const items = rows.filter(row => row.kind === kind)
    if (!items.length) return ''
    return `<h3 class="row">${title}<span class="spacer"></span>${items.length}</h3>
      ${items.map(item => `<button data-doc="${kind}" data-id="${esc(item.id)}" class="row" title="${esc(item.moduleName + ' / ' + item.name)}"
        aria-current="${item === selected}">${item.method ? `<b data-method="${esc(item.method)}">${esc(item.method)}</b>` : icon(glyph, 15)}
        <span class="truncate">${esc(item.name)}</span></button>`).join('')}`
  }).join('')
}

function documentText(c, entry) {
  const source = findDraft(c.project, entry.kind, entry.id)
  if (entry.kind === 'request') return requestMarkdown(source, c.project)
  if (entry.kind === 'document') return source.body
  return '```json\n' + source.body + '\n```'
}

function documentPane(c, selected) {
  if (!selected && c.book.query) return blank('没有匹配的文档', '试试搜索文档名称、接口路径或请求方法。', 'search')
  if (!selected) return blank(c.readonly ? '暂无文档' : '为这个模块编写文档',
    '保存的接口和数据模型也会在这里生成文档。', 'file',
    c.readonly ? [['api', 'api', '接口管理']] : [['write', 'plus', '新建文档'], ['api', 'api', '接口管理']])
  const { kind, id, name, moduleName } = selected
  const [glyph, title, edit] = catalogKinds[kind]
  const source = findDraft(c.project, kind, id)
  const pending = c.tabs.some(t => t.kind === kind && t.id === id && t.dirty)
  let content
  if (kind === 'request') content = `<article class="rq-doc">${requestPreview(source, c.project)}</article>`
  else if (kind === 'model') {
    content = `<section class="lib-preview">${resourcePreview(kind, source.body)}</section>
      <details><summary>JSON Schema</summary><pre class="md-raw">${esc(source.body)}</pre></details>`
  } else {
    const text = source.body.replace(/^# ([^\n]+)\n/, (match, heading) => heading.trim() === name ? '' : match)
    content = text.trim() ? resourcePreview(kind, text) : '<p class="muted">文档正文为空</p>'
  }
  return `<article class="book-paper"><header class="row"><div class="spacer">
    <p class="row muted">${icon(glyph, 15)}<span class="truncate">${esc(moduleName)}　/　${title}</span></p>
    <h1>${esc(name)}</h1></div><div class="row">
    <button class="btn" data-book="copy">${icon('copy', 15)}复制 Markdown</button>
    <button class="btn primary" data-book="edit">${icon(kind === 'request' && c.canRun ? 'api' : c.readonly ? 'eye' : 'edit', 15)}
      ${c.readonly && !(kind === 'request' && c.canRun) ? '查看定义' : edit}</button></div></header>
    ${pending ? '<div class="book-note">正在预览已保存的版本，未保存的修改仍保留在编辑标签中。</div>' : ''}
    ${content}</article>`
}

function selectDocument(c, entries) {
  return entries.find(item => item.kind === c.book.kind && item.id === c.book.id) || entries[0]
}

function documentsView(c) {
  const groups = [{ id: '*', name: '全部模块' }, { id: '', name: '默认模块' }, ...c.project.modules]
  if (!groups.some(group => group.id === c.book.module)) c.book.module = '*'
  const entries = catalogEntries(c.project, c.book)
  const selected = selectDocument(c, entries)
  return `<aside class="side book-index"><div class="row"><h2 class="spacer">项目文档</h2>
    ${c.readonly ? '' : `<button class="btn primary" data-book="new" aria-label="新建项目文档资源" title="新建">${icon('plus', 18)}</button>`}</div>
    <label class="book-search">${icon('search', 15)}
      <input type="search" aria-label="搜索文档和接口" placeholder="搜索文档和接口" value="${esc(c.book.query)}"></label>
    <label class="row">${icon('layers')}<select aria-label="选择文档模块" class="spacer">
      ${groups.map(group => `<option value="${esc(group.id)}" ${c.book.module === group.id ? 'selected' : ''}>${esc(group.name)}</option>`).join('')}</select></label>
    <div class="book-items">${documentList(c, entries, selected)}</div></aside>
    <main class="main-pane book-reader"><button class="book-back" data-book="back">${icon('chevron-left')}项目文档</button><div class="book-detail">${documentPane(c, selected)}</div>${status(c)}</main>`
}

function mountDocuments(c) {
  const list = $('.book-items', root)
  const query = $('.book-search input', root)
  const group = $('.book-index select', root)
  const paper = $('.book-detail', root)
  const container = $('.stage', root)
  let selected = selectDocument(c, catalogEntries(c.project, c.book))
  const refresh = () => {
    const rows = catalogEntries(c.project, c.book)
    selected = selectDocument(c, rows)
    list.innerHTML = documentList(c, rows, selected)
    list.scrollTop = 0
    paper.innerHTML = documentPane(c, selected)
    paper.scrollTop = 0
  }
  query.oninput = () => { c.book.query = query.value; refresh() }
  query.onkeydown = event => {
    if (event.isComposing) return
    if (event.key === 'ArrowDown' || event.key === 'Enter') $('button', list)?.focus()
  }
  group.onchange = () => { c.book.module = group.value; refresh() }
  const create = kind => beginCreate(c, kind, c.book.module === '*' ? '' : c.book.module)
  container.onclick = event => {
    const button = event.target.closest('button')
    if (!button || !container.contains(button)) return
    const { doc, id, book, act } = button.dataset
    if (doc) {
      c.book.id = id
      c.book.kind = doc
      selected = selectDocument(c, catalogEntries(c.project, c.book))
      $('[aria-current=true]', list)?.setAttribute('aria-current', 'false')
      button.setAttribute('aria-current', 'true')
      paper.innerHTML = documentPane(c, selected)
      paper.scrollTop = 0
      container.classList.add('book-reading')
    } else if (book === 'back') {
      container.classList.remove('book-reading')
      $('[aria-current=true]', list)?.focus()
    } else if (book === 'edit' && selected) {
      c.open(selected.kind, selected.id)
    } else if (book === 'copy' && selected) {
      run(async () => { await copy(documentText(c, selected)); c.toast('已复制 Markdown', 'success') })
    } else if (act === 'write' && !c.readonly) create('document')
    else if (book === 'new' && !c.readonly) {
      const menu = modal('新建', `<div class="cloud-list">${[['document', 'file', 'Markdown 文档'], ['model', 'box', '数据模型'], ['module', 'layers', '模块']]
        .map(([kind, glyph, label]) => `<button data-add="${kind}" class="row">${icon(glyph)}新建${label}</button>`).join('')}</div>`)
      $('.cloud-list', menu).onclick = item => {
        const add = item.target.closest('[data-add]')
        if (add) { menu.close(); create(add.dataset.add) }
      }
    }
  }
}
