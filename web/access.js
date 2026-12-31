import { esc, icon } from './ui.js'
import { canWrite, roleName } from './state.js'

const basicRoles = ['viewer', 'runner', 'editor']
const assignable = ctx => ctx.meta?.role === 'owner' ? [...basicRoles, 'maintainer'] : basicRoles
const roleNote = '查看者可浏览项目，执行者可运行已保存的接口和场景，编辑者还能修改项目。维护者可管理这三类成员。'

const sections = {
  users: {
    title: '用户管理', add: '新建用户', search: '搜索用户名',
    note: '管理员可维护站点账号。项目所有者和维护者可在项目设置中分配成员权限。',
    filters: { admin: '管理员', user: '普通用户', disabled: '已停用' },
  },
  members: {
    title: '项目成员', add: '添加成员', search: '搜索成员',
    note: roleNote + '仅所有者可设置维护者。',
    filters: roleName,
  },
  versions: {
    title: '版本历史', search: '搜索版本号或提交人',
    note: '云端保留最近 100 个项目快照。恢复历史内容会创建一个新版本。',
  },
  projectAudit: {
    title: '项目审计', search: '搜索已加载的成员、操作或版本',
    note: '仅所有者可查看最近 10,000 条记录。执行记录表示已授权执行，结果以请求历史或测试报告为准。',
    filters: { project: '项目版本', member: '成员变更', execute: '在线执行' },
  },
  siteAudit: {
    title: '站点审计', search: '搜索已加载的账号或操作',
    note: '仅站点管理员可查看最近 10,000 条记录。项目成员、版本和执行记录由项目所有者在「项目审计」中查看。',
    filters: { account: '账号管理', session: '登录与退出', pair: '桌面配对' },
  },
}
const projectPath = ctx => '/api/projects/' + encodeURIComponent(ctx.meta.id)
const isAudit = section => section === 'siteAudit' || section === 'projectAudit'
function canView(ctx, section) {
  if (section === 'users' || section === 'siteAudit') return ctx.user.admin
  if (section === 'projectAudit') return ctx.meta?.role === 'owner'
  return !!ctx.meta && (section === 'members' || section === 'versions')
}
const canManage = (ctx, section) => section === 'users' ? ctx.user.admin :
  section === 'members' && ['owner', 'maintainer'].includes(ctx.meta?.role)
function canChangeMember(ctx, user) {
  return canManage(ctx, 'members') && user?.id && user.id !== ctx.user.id &&
    (user.role == null || assignable(ctx).includes(user.role))
}
const pageSize = 25

export function renderAccess(ctx, section) {
  const { title, add, search, note, filters } = sections[section]
  if (!canView(ctx, section)) {
    const msg = section === 'users' || section === 'siteAudit' ? '仅站点管理员可访问' :
      section === 'projectAudit' ? '仅项目所有者可访问' : '请先打开项目'
    return `<div class="ac-empty">${icon('lock')} ${msg}</div>`
  }
  return `<section class="ac-panel">
    <header class="row">
      <h2>${title}</h2><span class="ac-counter" aria-live="polite"></span><span class="spacer"></span>
      <button class="icon-btn" data-ac="reload" title="刷新列表" aria-label="刷新列表">${icon('refresh')}</button>
      ${add && canManage(ctx, section) ? `<button data-ac="add" class="btn primary" disabled>${icon('plus')}${add}</button>` : ''}
    </header>
    <p class="ac-note">${note}</p>
    <div class="row ac-toolbar">
      <label class="ac-search">${icon('search')}<input type="search" placeholder="${search}" aria-label="${search}"></label>
      ${filters ? `<select aria-label="筛选${isAudit(section) ? '操作' : '角色'}"><option value="">全部${isAudit(section) ? '操作' : '角色'}</option>${Object.entries(filters)
        .map(([value, label]) => `<option value="${value}">${label}</option>`).join('')}</select>` : ''}
    </div>
    <div class="ac-results"><div class="ac-empty" role="status">正在载入…</div></div>
    <dialog class="ac-dialog" aria-labelledby="ac-title"></dialog>
  </section>`
}

function accountRow(ctx, section, user, index) {
  const site = section === 'users'
  const self = user.id === ctx.user.id
  const role = site ? (user.admin ? '管理员' : '普通用户') : Object.hasOwn(roleName, user.role) ? roleName[user.role] : '未知角色'
  const enabled = !user.disabled
  const elevated = site ? user.admin : ['owner', 'maintainer'].includes(user.role)
  const editable = site ? !self : canChangeMember(ctx, user)
  const action = (key, label, danger = false) =>
    `<button data-ac="${key}" data-index="${index}" aria-label="${label} · ${esc(user.username)}" class="ac-link${danger ? ' ac-danger' : ''}">${label}</button>`
  return `<tr>
    <td><div class="row">
      <span class="ac-avatar${enabled ? '' : ' ac-dim'}" aria-hidden="true">${esc(Array.from(user.username)[0]?.toUpperCase())}</span>
      <bdi class="truncate" title="${esc(user.username)}">${esc(user.username)}</bdi>
      ${self ? '<small class="ac-tag">我</small>' : ''}${user.sso ? '<small class="ac-tag">SSO</small>' : ''}
    </div></td>
    <td><span class="ac-role${elevated ? ' ac-elevated' : ''}">${elevated ? icon('shield', 14) : ''}${role}</span></td>
    <td><span class="ac-status${enabled ? '' : ' ac-dim'}">${enabled ? '正常' : '已停用'}</span></td>
    ${canManage(ctx, section) ? `<td class="ac-actions">
      ${editable && (site || enabled) ? action('role', '修改角色') : ''}
      ${site && !user.sso ? action('password', self ? '修改密码' : '重置密码') : ''}
      ${editable ? (site ? action('toggle', enabled ? '停用' : '启用', enabled) : action('remove', '移除', true)) : ''}
      ${!editable && (!site || user.sso) ? '<span class="muted">—</span>' : ''}
    </td>` : ''}
  </tr>`
}

function versionRow(ctx, row, index) {
  const current = row.version === ctx.meta.version
  const date = new Date(row.created_at * 1000)
  return `<tr>
    <td><div class="row">${icon('history', 15)}<strong>v${esc(row.version)}</strong>
      ${current ? '<small class="ac-tag">当前</small>' : ''}</div></td>
    <td><bdi class="truncate" title="${esc(row.username)}">${esc(row.username)}</bdi></td>
    <td class="ac-time">${esc(date.toLocaleString('zh-CN', { hour12: false }))}</td>
    <td class="ac-actions"><button class="ac-link" data-ac="preview" data-index="${index}" aria-label="查看版本 ${esc(row.version)}">${current ? '查看快照' : '查看差异'}</button></td>
  </tr>`
}

const eventNames = new Map(Object.entries({
  'project.create': '创建项目', 'project.update': '保存项目版本',
  'member.add': '添加成员', 'member.role': '修改角色', 'member.remove': '移除成员',
  'execute.request': '发起在线请求', 'execute.scenario': '发起场景测试',
  'account.bootstrap': '创建首个管理员', 'account.create': '创建账号',
  'account.disable': '停用账号', 'account.enable': '启用账号', 'account.password': '修改密码',
  'account.promote': '设为管理员', 'account.demote': '取消管理员资格',
  'session.web': '网页登录', 'session.desktop': '桌面端登录', 'session.logout': '退出登录',
  'pair.create': '生成配对码', 'pair.exchange': '完成桌面配对',
}))
const eventIcons = new Map(Object.entries({
  account: 'user', session: 'shield', pair: 'monitor', project: 'layers', member: 'users', execute: 'play',
}))
const dayFormat = new Intl.DateTimeFormat('zh-CN', { year: 'numeric', month: 'long', day: 'numeric', weekday: 'short' })
const clockFormat = new Intl.DateTimeFormat('zh-CN', { hour12: false, hour: '2-digit', minute: '2-digit', second: '2-digit' })

const auditPageSize = 50
function auditMatches(section, rows, keyword, filter) {
  const matches = []
  rows.forEach((event, i) => {
    const group = event.action.split('.')[0]
    if (filter && group !== filter) return
    const label = eventNames.get(event.action) || '其他操作'
    const role = Object.hasOwn(roleName, event.role) ? roleName[event.role] : ''
    const version = section === 'projectAudit' && event.version > 0 ? 'v' + event.version : ''
    if (![event.actor, label, event.target, role, event.action, version].join(' ').toLowerCase().includes(keyword)) return
    matches.push({ event, i, group, label, role, version })
  })
  return matches
}

function auditRows(section, rows, keyword, filter, page, cursor) {
  const matches = auditMatches(section, rows, keyword, filter)
  const pages = Math.ceil(matches.length / auditPageSize)
  const visible = matches.slice(page * auditPageSize, (page + 1) * auditPageSize)
  let previous
  const lines = visible.map(({ event, i, group, label, role, version }) => {
    const date = new Date(event.created * 1000)
    const day = dayFormat.format(date)
    const divider = day === previous ? '' : `<h3>${day}</h3>`
    previous = day
    return `${divider}<article class="ac-event">
      <time datetime="${date.toISOString()}">${clockFormat.format(date)}</time>
      <span class="ac-node" data-group="${esc(group)}">${icon(eventIcons.get(group) || 'info', 15)}</span>
      <div class="row">
        <bdi>${esc(event.actor)}</bdi><span class="muted">${label}</span>
        ${event.target ? `<bdi>${esc(event.target)}</bdi>` : ''}
        ${role ? `<small class="ac-tag">${esc(role)}</small>` : ''}
        ${version ? `<button class="ac-link" data-ac="inspect" data-index="${i}" aria-label="查看快照 ${esc(version)}" title="查看项目快照">${esc(version)} ${icon('chevron-right', 12)}</button>` : ''}
      </div>
    </article>`
  }).join('')
  return `<div class="ac-timeline">${lines || '<div class="ac-empty">已加载的记录中暂无匹配项</div>'}</div>
    <div class="row ac-pages">
      <span>已加载 ${rows.length} 条 · 匹配 ${matches.length} 条</span>
      <span class="spacer"></span>
      ${pages > 1 ? `<button class="icon-btn" data-ac="prev" aria-label="上一页" ${page ? '' : 'disabled'}>${icon('chevron-left')}</button>
        ${page + 1} / ${pages}
        <button class="icon-btn" data-ac="next" aria-label="下一页" ${page + 1 >= pages ? 'disabled' : ''}>${icon('chevron-right')}</button>` : ''}
      ${cursor && page + 1 >= pages ? '<button class="btn small" data-ac="older">加载更早记录</button>' : ''}
    </div>`
}

export function renderRows(ctx, section, rows, query, filter, page, cursor = null) {
  if (!canView(ctx, section)) return ''
  const history = section === 'versions'
  const keyword = query.trim().toLowerCase()
  if (isAudit(section)) return auditRows(section, rows, keyword, filter, page, cursor)
  const hits = []
  rows.forEach((row, i) => {
    if (!row.username.toLowerCase().includes(keyword) && !(history && ('v' + row.version).includes(keyword))) return
    const role = section === 'users' ? (row.admin ? 'admin' : 'user') : row.role
    if (filter && (filter === 'disabled' ? !row.disabled : role !== filter)) return
    hits.push(i)
  })
  if (!hits.length) return '<div class="ac-empty">暂无匹配记录</div>'
  const pages = Math.ceil(hits.length / pageSize)
  const headings = history ? ['版本', '提交人', '保存时间', '操作'] : ['用户名', '角色', '状态']
  if (!history && canManage(ctx, section)) headings.push('操作')
  const pageRows = hits.slice(page * pageSize, (page + 1) * pageSize)
  return `<div class="card ac-table-wrap">
    <table class="ac-table ac-${section}">
      <thead><tr>${headings.map(h => `<th scope="col">${h}</th>`).join('')}</tr></thead>
      <tbody>${pageRows.map(i => history ? versionRow(ctx, rows[i], i) : accountRow(ctx, section, rows[i], i)).join('')}</tbody>
    </table>
  </div>${pages > 1 ? `<div class="row ac-pages">
    <span>共 ${hits.length} 项</span><span class="spacer"></span>
    <button class="icon-btn" data-ac="prev" aria-label="上一页" ${!page ? 'disabled' : ''}>${icon('chevron-left')}</button>
    ${page + 1} / ${pages}
    <button class="icon-btn" data-ac="next" aria-label="下一页" ${page + 1 === pages ? 'disabled' : ''}>${icon('chevron-right')}</button>
  </div>` : ''}`
}

// Compare resource identities, so moving or renaming a resource counts once.
function resources(project) {
  const map = new Map()
  const put = (kind, id, name, value) => map.set(kind + '/' + id, { kind, name, value })
  const { name, description, folders } = project
  put('项目', '', name, { name, description, folders })
  for (const [key, kind] of Object.entries({
    modules: '模块', documents: '文档', requests: '接口', datasets: '测试数据', scenarios: '场景', suites: '测试套件',
  })) {
    for (const item of project[key] ?? []) {
      // updateSnapshot populates missing options locally. Server snapshots omit
      // this array when no step overrides are present.
      const value = key === 'scenarios' && !item.options ? { ...item, options: [] } : item
      put(kind, item.id, item.name || item.url, value)
    }
  }
  for (const [name, schema] of Object.entries(project.models ?? {})) {
    const module_id = Object.hasOwn(project.model_modules ?? {}, name) ? project.model_modules[name] : ''
    put('数据模型', name, name, { schema, module_id })
  }
  return map
}

// An object key order change alone does not affect a project. Step and data
// arrays, however, retain their positional meaning.
function sameValue(a, b) {
  if (a === b) return true
  if (a === null || b === null || typeof a !== 'object' || typeof b !== 'object') return false
  if (Array.isArray(a) !== Array.isArray(b)) return false
  const keys = Object.keys(a)
  return keys.length === Object.keys(b).length && keys.every(k => Object.hasOwn(b, k) && sameValue(a[k], b[k]))
}

export function compareProjects(current, snapshot, withValues = false) {
  const before = resources(current)
  const after = resources(snapshot)
  const changes = []
  for (const key of new Set([...before.keys(), ...after.keys()])) {
    const prev = before.get(key)
    const next = after.get(key)
    if (prev && next && sameValue(prev.value, next.value)) continue
    const { kind, name } = next || prev
    const type = kind === '接口' && (next || prev).value.quick ? '快捷请求' : kind
    const change = { kind: type, name, action: !prev ? '新增' : !next ? '移除' : '修改' }
    if (withValues) Object.assign(change, { before: prev?.value, after: next?.value })
    changes.push(change)
  }
  return changes
}

const fieldLabels = new Map(Object.entries({
  name: '名称', description: '说明', method: '请求方法', url: '请求地址', headers: '请求头',
  module_id: '所属模块', folder: '目录', folders: '目录列表', body: '正文', example: '响应示例',
  schema: '数据结构', steps: '测试步骤', options: '步骤设置', rows: '数据行', scene_ids: '场景',
  data: '内嵌数据', dataset_id: '数据来源', rules: '断言与提取', quick: '快捷请求',
  timeout_ms: '超时（毫秒）', wait_ms: '等待（毫秒）', stop_on_fail: '失败时停止',
}))

function fieldValue(value) {
  if (value === undefined) return '<span class="muted">无此字段</span>'
  const text = typeof value === 'string' && value.includes('\n') ? value : JSON.stringify(value, null, 2)
  return esc(text.slice(0, 2000)) + (text.length > 2000 ? '…（已截断）' : '')
}

// Only expand changed branches of the selected resource. Keep the entire
// selected project available as plain text separately, never as executable HTML.
function fieldRows(change) {
  const rows = []
  function visit(a, b, path) {
    if (sameValue(a, b)) return
    if (a && b && typeof a === 'object' && typeof b === 'object' && Array.isArray(a) === Array.isArray(b)) {
      for (const key of new Set([...Object.keys(a), ...Object.keys(b)])) {
        visit(Object.hasOwn(a, key) ? a[key] : undefined, Object.hasOwn(b, key) ? b[key] : undefined,
          path + (Array.isArray(a) ? '[' + key + ']' : '[' + JSON.stringify(key) + ']'))
        if (rows.length > 100) return
      }
      return
    }
    rows.push(`<tr><th colspan="2">${esc(path)}</th></tr><tr>
      <td>${fieldValue(a)}</td><td>${fieldValue(b)}</td></tr>`)
  }
  const a = change.before ?? {}
  const b = change.after ?? {}
  for (const key of new Set([...Object.keys(a), ...Object.keys(b)])) {
    visit(Object.hasOwn(a, key) ? a[key] : undefined, Object.hasOwn(b, key) ? b[key] : undefined, fieldLabels.get(key) || key)
    if (rows.length > 100) break
  }
  if (rows.length > 100) rows[100] = '<tr><th colspan="2">仅展示前 100 个字段变化</th></tr>'
  return rows.join('')
}

const diffPageSize = 60
function diffList(filtered, limit) {
  if (!filtered.length) return '<div class="ac-empty">暂无匹配的变化</div>'
  return filtered.slice(0, limit).map(({ action, kind, name }, index) =>
    `<button type="button" data-resource="${index}" aria-pressed="${!index}">
      <span class="ac-tag" data-kind="${action}">${action}</span>
      <span class="col"><small>${kind}</small><bdi class="truncate" title="${esc(name)}">${esc(name)}</bdi></span>
    </button>`).join('') + (limit < filtered.length ?
    `<button type="button" class="ac-link" data-expand>显示更多 · 余 ${filtered.length - limit} 项</button>` : '')
}

function diffDetail(change, current, selected) {
  if (!change) return '<div class="ac-empty">请选择资源</div>'
  return `<table aria-label="${esc(change.name)} 的字段变化">
    <thead><tr><th scope="col">当前 v${esc(current)}</th><th scope="col">所选 v${esc(selected)}</th></tr></thead>
    <tbody>${fieldRows(change)}</tbody></table>`
}

function previewHtml(ctx, selected, changes) {
  const project = selected.project
  const counts = ['全部', '新增', '修改', '移除'].map((key, i) => {
    const n = i ? changes.filter(item => item.action === key).length : changes.length
    return `<button type="button" data-change="${key}" aria-pressed="${!i}">${key} <b>${n}</b></button>`
  }).join('')
  return `<div class="ac-snapshot">
    <strong>${esc(project.name)}</strong>
    <p class="muted">${project.requests.length} 个请求 · ${project.documents.length} 篇文档 · ${Object.keys(project.models).length} 个模型 · ${project.scenarios.length} 个场景 · ${project.suites?.length ?? 0} 个套件</p>
    ${changes.length ? `<div class="ac-diff">
      <div class="row ac-diff-filter">
        <div role="group" aria-label="筛选资源变化">${counts}</div>
        <label class="ac-search">${icon('search')}<input type="search" placeholder="搜索资源名称或类型" aria-label="搜索资源名称或类型"></label>
      </div>
      <div class="ac-diff-grid">
        <div class="ac-resource-list">${diffList(changes, diffPageSize)}</div>
        <div class="ac-fields" tabindex="0" aria-live="polite">${diffDetail(changes[0], ctx.meta.version, selected.version)}</div>
      </div>
    </div>` : selected.version !== ctx.meta.version ? '<p>资源内容与当前版本一致</p>' : ''}
    <details><summary>查看项目快照 JSON</summary><pre tabindex="0"></pre></details>
  </div>`
}

function mountDiff(root, changes, current, selected) {
  const list = root.querySelector('.ac-resource-list')
  const detail = root.querySelector('.ac-fields')
  const search = root.querySelector('input')
  let filtered = changes
  let filter = '全部'
  let limit = diffPageSize
  function select(index) {
    detail.innerHTML = diffDetail(filtered[index], current, selected)
    detail.scrollTop = 0
    for (const button of list.querySelectorAll('[data-resource]')) {
      button.setAttribute('aria-pressed', Number(button.dataset.resource) === index)
    }
  }
  function refilter() {
    const query = search.value.trim().toLowerCase()
    filtered = changes.filter(item => (filter === '全部' || item.action === filter) &&
      [item.kind, item.name, item.before?.name].join(' ').toLowerCase().includes(query))
    limit = diffPageSize
    list.innerHTML = diffList(filtered, limit)
    list.scrollTop = 0
    select(0)
  }
  search.oninput = refilter
  search.onkeydown = event => { if (event.key === 'Enter') event.preventDefault() }
  root.onclick = event => {
    const button = event.target.closest('button')
    if (!button) return
    const { change, resource, expand } = button.dataset
    if (change) {
      filter = change
      for (const node of root.querySelectorAll('[data-change]')) node.setAttribute('aria-pressed', node === button)
      refilter()
    } else if (resource != null) select(Number(resource))
    else if (expand != null) {
      const oldLimit = limit
      limit += diffPageSize
      list.innerHTML = diffList(filtered, limit)
      select(oldLimit)
      list.querySelector(`[data-resource="${oldLimit}"]`).focus()
    }
  }
}

export function memberCandidates(users, members) {
  const joined = new Set(members.map(item => item.id))
  return users.filter(item => !item.disabled && !joined.has(item.id))
}

function passwordFields() {
  return `<label>新密码<input type="password" name="password" autocomplete="new-password"
    required maxlength="256" placeholder="8 至 256 字节"></label>
    <label>确认密码<input type="password" name="repeat" autocomplete="new-password" required maxlength="256"></label>`
}

function roleOptions(ctx, site, user) {
  const options = site ? { user: '普通用户', admin: '管理员' } :
    Object.fromEntries(assignable(ctx).map(role => [role, roleName[role]]))
  const role = site ? (user?.admin ? 'admin' : 'user') : user?.role
  return `<label>${site ? '站点' : '项目'}角色<select name="role">${Object.entries(options).map(([value, title]) =>
    `<option value="${value}" ${role === value ? 'selected' : ''}>${title}</option>`).join('')}</select></label>`
}

// The server is authoritative. Keep the UI paths equally restrictive and send
// only the field being edited, preserving concurrent changes to other fields.
export async function changeAccess(ctx, section, action, user, fields) {
  if (section === 'members' && canChangeMember(ctx, user)) {
    const path = projectPath(ctx) + '/members/' + encodeURIComponent(user.id)
    if (action === 'remove') return ctx.api(path, { method: 'DELETE', body: {} })
    if (!user.disabled && ['role', 'add'].includes(action) && assignable(ctx).includes(fields.role)) {
      return ctx.api(path, { method: 'PUT', body: { role: fields.role } })
    }
  }
  if (section === 'users' && ctx.user.admin) {
    if (action === 'add' || action === 'password') {
      if (fields.password !== fields.repeat) throw new Error('两次输入的密码不一致')
      const bytes = new TextEncoder().encode(fields.password).length
      if (bytes < 8 || bytes > 256 || !fields.password.trim()) throw new Error('密码须为 8 至 256 字节，且不能全为空白')
    }
    if (action === 'add') {
      const username = fields.username.trim()
      if (!username || Array.from(username).length > 64) throw new Error('用户名须为 1 至 64 个字符')
      const body = { username, password: fields.password, admin: fields.role === 'admin' }
      return ctx.api('/api/users', { method: 'POST', body })
    }
    const update = body => ctx.api('/api/users/' + encodeURIComponent(user.id), { method: 'PUT', body })
    if (action === 'password' && !user.sso) return update({ password: fields.password })
    if (user.id !== ctx.user.id) {
      if (action === 'toggle') return update({ disabled: !user.disabled })
      if (action === 'role' && ['admin', 'user'].includes(fields.role)) return update({ admin: fields.role === 'admin' })
    }
  }
  throw new Error('当前角色无法执行此操作')
}

export function mountAccess(root, ctx, section) {
  if (!canView(ctx, section)) return
  const panel = root.querySelector('.ac-panel')
  const results = panel.querySelector('.ac-results')
  const search = panel.querySelector('[type=search]')
  const filter = panel.querySelector('.ac-toolbar select')
  const add = panel.querySelector('[data-ac=add]')
  const reload = panel.querySelector('[data-ac=reload]')
  const dialog = panel.querySelector('dialog')
  const site = section === 'users'
  const audit = isAudit(section)
  const path = site ? '/api/users' : section === 'siteAudit' ? '/api/admin/audit' :
    projectPath(ctx) + '/' + (audit ? 'audit' : section)
  const projectId = ctx.meta?.id
  const accountId = ctx.user.id
  const active = () => panel.isConnected && ctx.user?.id === accountId && ctx.meta?.id === projectId && canView(ctx, section)
  let rows = []
  let cursor = null
  let page = 0
  let busy = false

  function draw() {
    results.innerHTML = renderRows(ctx, section, rows, search.value, filter?.value, page, cursor)
  }
  function refilter() {
    page = 0
    draw()
  }
  search.oninput = refilter
  if (filter) filter.onchange = refilter

  async function load(older = false) {
    busy = true
    reload.disabled = true
    if (add) add.disabled = true
    try {
      const data = await ctx.api(older ? path + '?before=' + cursor : path)
      if (!active()) return
      const fullyMatched = older && auditMatches(section, rows, search.value.trim().toLowerCase(), filter?.value)
        .length === (page + 1) * auditPageSize
      if (audit) {
        cursor = Number.isSafeInteger(data.next) && data.next > 0 ? data.next : null
        rows = older ? rows.concat(data.events) : data.events
      } else rows = data[section]
      panel.querySelector('.ac-counter').textContent = rows.length + (cursor ? '+' : '')
      if (add) add.disabled = false
      if (older) {
        const count = auditMatches(section, rows, search.value.trim().toLowerCase(), filter?.value).length
        if (fullyMatched && count > (page + 1) * auditPageSize) {
          page++
          panel.scrollIntoView?.({ block: 'start' })
        }
        draw()
      } else refilter()
    } catch (error) {
      if (!active()) return
      if (older && ![401, 403, 404].includes(error.status)) {
        ctx.toast(error.message, 'error')
        return
      }
      rows = []
      cursor = null
      panel.querySelector('.ac-counter').textContent = ''
      results.innerHTML = `<div class="ac-empty" role="alert">${icon('alert')}${esc(error.message)}
        <button class="ac-link" data-ac="reload">重试</button></div>`
    } finally {
      busy = false
      reload.disabled = false
    }
  }

  function showDialog(title, content, label, onSubmit, danger = false) {
    dialog.innerHTML = `<form class="ac-form">
      <h3 id="ac-title">${esc(title)}</h3>${content}
      <div role="alert" class="ac-danger"></div>
      <div class="row ac-footer">
        <button type="button" class="btn" data-ac="close">${label ? '取消' : '关闭'}</button>
        ${label ? `<button class="btn ${danger ? 'danger' : 'primary'}" type="submit">${label}</button>` : ''}
      </div></form>`
    const form = dialog.querySelector('form')
    let saving = false
    dialog.oncancel = event => { if (saving) event.preventDefault() }
    dialog.onclose = () => {
      if (!dialog.open) dialog.replaceChildren()
    }
    form.onsubmit = async event => {
      event.preventDefault()
      if (!label || !onSubmit || saving || !active()) return
      const fields = form.querySelector('input, select') ? Object.fromEntries(new FormData(form)) : {}
      saving = true
      form.querySelectorAll('button').forEach(button => { button.disabled = true })
      try {
        await onSubmit(fields)
        if (!active() || !form.isConnected || !dialog.open) return
        dialog.close()
        await load()
      } catch (error) {
        form.querySelector('[role=alert]').textContent = error.message
      } finally {
        saving = false
        form.querySelectorAll('button').forEach(button => { button.disabled = false })
      }
    }
    if (!dialog.open) dialog.showModal()
  }

  async function accountDialog(action, user) {
    if (!canManage(ctx, section)) return
    let candidates = []
    const name = `<bdi>${esc(user?.username)}</bdi>`
    let title = sections[section].add
    let content
    if (action === 'add' && !site) {
      const data = await ctx.api('/api/users')
      if (!active()) return
      candidates = memberCandidates(data.users, rows)
      if (!candidates.length) {
        showDialog(title, '<p>暂无可添加的用户。请联系站点管理员创建账号，或让新成员通过单点登录创建账号。</p>')
        return
      }
      content = `<label>选择用户<select name="member" required>
        <option value="">选择已有账号</option>${candidates.map(user =>
          `<option value="${esc(user.id)}">${esc(user.username)}</option>`).join('')}</select></label>
        ${roleOptions(ctx, false)}<p class="muted">${roleNote}</p>`
    } else if (action === 'add') {
      content = `<label>用户名<input name="username" required autocomplete="off" autofocus></label>
        ${passwordFields()}${roleOptions(ctx, true)}`
    } else if (action === 'role') {
      title = '修改角色'
      content = `<p>为 ${name} 分配角色</p>${roleOptions(ctx, site, user)}
        <p class="muted">${site ? '修改站点角色后，该用户需要重新登录。' : roleNote}</p>`
    } else if (action === 'password') {
      title = user.id === ctx.user.id ? '修改密码' : '重置密码'
      content = `<p>${name} 需在所有设备上重新登录。</p>${passwordFields()}`
    } else if (action === 'toggle') {
      title = user.disabled ? '启用账号' : '停用账号'
      content = user.disabled ? `<p>${name} 将可以重新登录。</p>` : `<p>${name} 将退出所有设备。项目成员关系会保留。</p>`
    } else if (action === 'remove') {
      title = '移除成员'
      content = `<p>${name} 将失去对项目「${esc(ctx.meta.name)}」的访问权限。已保存在本机的副本仍会保留。</p>`
    } else return
    showDialog(title, content, title, async fields => {
      const target = user || candidates.find(item => item.id === fields.member)
      await changeAccess(ctx, section, action, target, fields)
      if (!active()) return
      ctx.toast(title + '成功', 'success')
      if (action === 'password' && target.id === ctx.user.id) {
        dialog.close()
        await ctx.api('/api/me') // Session invalidation returns to the shared login flow.
      }
    }, action === 'remove' || (action === 'toggle' && !user.disabled))
  }

  async function preview(row) {
    const version = row.version
    const selected = await ctx.api(projectPath(ctx) + '/versions/' + encodeURIComponent(version))
    if (!active()) return
    if (selected.id !== projectId || selected.version !== version) throw new Error('项目或版本不匹配，请刷新后重试')
    const baseline = ctx.meta.version
    const outdated = rows.some(row => row.version > ctx.meta.version)
    const restore = !audit && !ctx.readonly && canWrite(ctx.meta.role) && !outdated && version < ctx.meta.version
    const warning = outdated ? '<p class="ac-danger">云端已有新版本。请重新打开项目后再恢复。</p>' : ''
    const changes = version === baseline ? [] : compareProjects(ctx.project, selected.project, true)
    const title = version === baseline ? '项目快照 · v' + version : '版本对比 · v' + baseline + ' → v' + version
    showDialog(title, warning + previewHtml(ctx, selected, changes), restore ? '恢复此版本' : '', () => {
      showDialog('确认恢复版本', `<p>将项目「${esc(ctx.meta.name)}」的内容替换为 v${esc(version)}，并创建一个新版本。其他成员同步后将看到这些变化。</p>`,
        '确认恢复', () => {
          if (ctx.readonly || !canWrite(ctx.meta.role) || ctx.meta.version !== baseline) throw new Error('当前项目已变更，请重新查看差异后再恢复')
          return ctx.restore(selected.project)
        }, true)
      // Hand off to the confirmation form without closing the dialog.
    })
    if (changes.length) mountDiff(dialog.querySelector('.ac-diff'), changes, baseline, version)
    const details = dialog.querySelector('details')
    details.ontoggle = () => {
      if (details.open) details.querySelector('pre').textContent = JSON.stringify(selected.project, null, 2)
    }
  }

  panel.onclick = async event => {
    const button = event.target.closest('button[data-ac]')
    if (!button || busy || button.disabled || !active()) return
    const action = button.dataset.ac
    if (action === 'close') return dialog.close()
    if (action === 'reload') return load()
    if (action === 'older' && audit && cursor) return load(true)
    if (action === 'prev' || action === 'next') {
      page += action === 'prev' ? -1 : 1
      draw()
      panel.scrollIntoView?.({ block: 'start' })
      return
    }
    busy = true
    button.disabled = true
    try {
      const row = rows[button.dataset.index]
      if (action === 'preview' || action === 'inspect') await preview(row)
      else await accountDialog(action, row)
    } catch (error) {
      if (active()) ctx.toast(error.message, 'error')
    } finally {
      busy = false
      button.disabled = false
    }
  }
  return load()
}
