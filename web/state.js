import { uid } from './ui.js'

export const roleName = {
  owner: '所有者', maintainer: '维护者', editor: '编辑者', runner: '执行者', viewer: '查看者',
}

// No role (including an unknown role from a future server) implies write access.
export const canWrite = role => ['owner', 'maintainer', 'editor'].includes(role)
export const canExecute = role => role === 'runner' || canWrite(role)

// Only send credentials to the embedded server. User-entered target URLs are JSON data.
export function client(session, fetcher = fetch, onExpired = () => {}) {
  return async function api(path, { method = 'GET', body, signal } = {}) {
    const auditPage = method === 'GET' && /^\/api\/(?:projects\/[a-zA-Z0-9_-]+|admin)\/audit\?before=[1-9][0-9]*$/.test(path)
    if (!auditPage && !/^\/api\/[a-zA-Z0-9_/-]+$/.test(path)) throw new Error('无效的服务路径')
    const headers = { Accept: 'application/json' }
    const options = { method, headers, credentials: 'same-origin', redirect: 'error', cache: 'no-store', signal }
    if (method !== 'GET') {
      if (session.csrf) headers['x-csrf-token'] = session.csrf
      headers['Content-Type'] = 'application/json'
      options.body = JSON.stringify(body ?? {})
    }
    const res = await fetcher(path, options)
    const json = await res.json().catch(() => null)
    if (!res.ok || !json) {
      if (res.status === 401 && session.user) onExpired()
      throw Object.assign(new Error(json?.error || '服务暂不可用，请稍后重试'), { status: res.status })
    }
    return json
  }
}

export function emptyProject(name, description = '') {
  if (!name.trim()) throw new Error('请填写项目名称')
  return {
    id: uid(), name: name.trim(), description: description.trim(), revision: 0,
    requests: [], scenarios: [], suites: [], datasets: [], modules: [], folders: [], documents: [],
    models: {}, model_modules: {}, environments: [], active_env: '', history: [], reports: [],
  }
}

export function draftRequest(partial = {}) {
  return {
    method: 'GET', url: '', name: '', quick: false, module_id: '', folder: '', description: '',
    body: '', body_kind: 'none', auth_kind: 'none', auth_key: '', auth_value: '',
    query_state: { disabled: [], notes: {} }, headers: [], cookies: [], form: [],
    timeout_ms: 30000, follow: false, wait_ms: 0, example: '', request_schema: '', schema: '',
    validate_response: false, rules: [], pre: [],
    ...structuredClone(partial), id: uid(),
  }
}

export function findDraft(project, kind, id) {
  if (kind === 'model') {
    if (!Object.hasOwn(project.models, id)) return null
    return { name: id, module_id: Object.hasOwn(project.model_modules, id) ? project.model_modules[id] : '',
      body: JSON.stringify(project.models[id], null, 2) }
  }
  const all = kind === 'document' ? project.documents : project.requests
  return structuredClone(all.find(item => item.id === id))
}

export function newTab(kind, id, draft, dirty = false) {
  return { kind, id, draft, dirty, editor: {}, preview: {}, sent: null, response: null, controller: null }
}

export function titleOf(tab) {
  const name = tab?.draft.name?.trim()
  return name || (tab?.draft.quick ? '快捷请求' : '新建 HTTP 接口')
}

// The drop boundary is expressed in the original list. Move the tab itself so
// its in-flight response, editor state and unsaved data stay attached to it.
export function moveTab(ctx, tab, boundary) {
  const from = ctx.tabs.indexOf(tab)
  if (from < 0 || !Number.isInteger(boundary) || boundary < 0 || boundary > ctx.tabs.length) return false
  const to = boundary > from ? boundary - 1 : boundary
  if (from === to) return false
  ctx.tabs.splice(from, 1)
  ctx.tabs.splice(to, 0, tab)
  return true
}

export function trimTabs(ctx, tab, rightOnly) {
  const pivot = ctx.tabs.indexOf(tab)
  if (pivot < 0) return 0
  let kept = 0
  ctx.tabs = ctx.tabs.filter((item, i) => {
    if (item === tab || (rightOnly && i < pivot)) return true
    if (!item.dirty && !item.controller) return false
    kept++
    return true
  })
  if (!ctx.tabs.includes(ctx.active)) ctx.active = tab
  return kept
}

export function withRequest(project, request) {
  const draft = structuredClone(request)
  if (!draft.url.trim()) throw new Error('请填写请求地址')
  draft.name = draft.name.trim() || draft.url.split(/[?#]/, 1)[0].slice(0, 80) || '未命名接口'
  const next = structuredClone(project)
  const index = next.requests.findIndex(item => item.id === draft.id)
  if (index === -1) next.requests.push(draft)
  else next.requests[index] = draft
  if (!draft.quick && draft.folder) {
    const group = draft.module_id ? next.modules.find(item => item.id === draft.module_id) : next
    if (!group) throw new Error('所选模块已不存在')
    if (!group.folders.includes(draft.folder)) group.folders.push(draft.folder)
  }
  return next
}

export function unsaved(ctx) {
  return ctx.tabs.some(tab => tab.dirty) || !!ctx.automation.tabs?.some(tab => tab.dirty)
}

export function searchProject(project, raw) {
  const words = raw.toLowerCase().trim().split(/\s+/)
  const list = []
  function match(kind, id, name, tag, hint = '') {
    const text = [name, tag, hint].join(' ').toLowerCase()
    if (list.length < 100 && words.every(w => text.includes(w))) list.push({ kind, id, name, tag, hint })
  }
  for (const req of project.requests) match('request', req.id, req.name, req.method, req.url.split(/[?#]/, 1)[0])
  for (const doc of project.documents) match('document', doc.id, doc.name, '文档')
  for (const model of Object.keys(project.models)) match('model', model, model, '数据模型')
  for (const scene of project.scenarios ?? []) match('scene', scene.id, scene.name, '场景用例', scene.folder)
  for (const data of project.datasets ?? []) match('data', data.id, data.name, '测试数据')
  for (const suite of project.suites ?? []) match('suite', suite.id, suite.name, '测试套件')
  return list
}

export function updateSnapshot(ctx, data) {
  const { id, name, role, version, project } = data
  ctx.meta = { id, name, role, version }
  // Old snapshots omit suites and individual step settings. Keep nonempty
  // arrays in their original order because step settings are index-aligned.
  ctx.project = { ...project, suites: project.suites ?? [],
    scenarios: project.scenarios.map(scene => ({ ...scene, options: scene.options ?? [] })) }
}

// One in-flight write per project. Never silently retry with a newer version.
export async function persist(ctx, project) {
  if (ctx.readonly) throw new Error(ctx.canRun ? '执行者可以调试，不能保存项目' : '当前账号仅可浏览项目')
  if (ctx.saving) throw new Error('正在同步，请稍后保存')
  const { id, version } = ctx.meta
  ctx.saving = true
  try {
    const result = await ctx.api('/api/projects/' + id, { method: 'PUT', body: { version, project } })
    updateSnapshot(ctx, result)
    ctx.conflict = null
  } catch (err) {
    if (err.status === 409) ctx.conflict = { version, project: structuredClone(project) }
    throw err
  } finally {
    ctx.saving = false
  }
}

export async function execute(ctx, tab) {
  if (!ctx.canRun || tab.controller) return
  const source = ctx.readonly ? ctx.project.requests.find(r => r.id === tab.id) : tab.draft
  if (!source) throw new Error('仅可执行已保存的接口')
  const request = structuredClone(source)
  if (!request.url.trim()) throw new Error('请填写请求地址')
  const controller = new AbortController()
  tab.controller = controller
  tab.sent = request
  tab.response = null
  tab.preview = { version: ctx.meta.version }
  ctx.redraw()
  try {
    const job = ctx.readonly ? { request_id: source.id } : { request }
    tab.response = await ctx.api('/api/projects/' + ctx.meta.id + '/execute', {
      method: 'POST', body: { ...job, version: tab.preview.version }, signal: controller.signal,
    })
  } catch (err) {
    tab.response = { status: 0, body: '', error: controller.signal.aborted ? '已取消等待' : err.message }
  } finally {
    tab.controller = null
    if (!controller.signal.aborted && tab.response && ctx.tabs.includes(tab)) {
      ctx.history.unshift({ created: Date.now(), request, response: tab.response, version: tab.preview.version })
      // The response may include both bytes and text. Bound the in-memory replay list.
      let bytes = 0
      const keep = ctx.history.findIndex(({ response, request }, i) => {
        bytes += (response.body?.length || 0) + (response.bytes?.length || 0) + (request.body?.length || 0)
        return i >= 40 || (i > 0 && bytes > 4 * 1024 * 1024)
      })
      if (keep !== -1) ctx.history.length = keep
    }
    if (ctx.tab === tab && ctx.page === 'api') ctx.redraw()
  }
}

// The document reader only consumes a saved snapshot. Drafts and response
// payloads stay in their tabs, including when a search changes the selection.
export function catalogEntries(project, { module = '*', query = '' } = {}) {
  const moduleNames = new Map([['', '默认模块'], ...project.modules.map(m => [m.id, m.name])])
  const words = query.toLowerCase().trim().split(/\s+/)
  const rows = []
  function add(kind, id, name, group = '', method = '', path = '') {
    if (module !== '*' && group !== module) return
    const moduleName = moduleNames.get(group) || '默认模块'
    const text = [moduleName, name, method, path].join(' ').toLowerCase()
    if (words.every(term => text.includes(term))) rows.push({ kind, id, name, moduleName, method })
  }
  for (const doc of project.documents) add('document', doc.id, doc.name, doc.module_id)
  for (const req of project.requests) {
    if (!req.quick) add('request', req.id, req.name || '未命名接口', req.module_id, req.method,
      (req.url || '').split(/[?#]/, 1)[0])
  }
  for (const name of Object.keys(project.models)) {
    const group = Object.hasOwn(project.model_modules, name) ? project.model_modules[name] : ''
    add('model', name, name, group)
  }
  return rows
}
