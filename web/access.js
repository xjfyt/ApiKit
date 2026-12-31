import { esc, icon } from './ui.js'
import { canWrite, roleName } from './state.js'

const basicRoles = ['viewer', 'runner', 'editor']
const assignable = ctx => ctx.meta?.role === 'owner' ? [...basicRoles, 'maintainer'] : basicRoles
const roleDetails = {
  owner: '管理项目和维护者，查看项目审计。所有者固定。',
  maintainer: '编辑项目，管理查看者、执行者和编辑者。',
  editor: '执行请求和测试，调试草稿，导入 cURL，编辑、上传和恢复项目版本。',
  runner: '查看和拉取项目，生成请求代码，运行已保存的接口和测试，包括写入请求。',
  viewer: '查看项目、成员和版本，将项目副本拉取到本机。',
  admin: '管理站点账号和查看站点审计。访问项目仍需项目角色。',
  user: '创建自己的项目，按项目角色参与其他项目。',
}
const accountRoles = { admin: '管理员', user: '普通用户' }

const sections = {
  users: {
    title: '用户管理', add: '新建用户', search: '搜索用户名',
    note: '管理员可维护站点账号。项目所有者和维护者可在项目设置中分配成员权限。',
    filters: accountRoles,
  },
  members: {
    title: '项目成员', add: '添加成员', search: '搜索成员',
    note: '每位成员使用一个项目角色。移除成员后，已下载的副本仍由对方保管。',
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
  if (!ctx.user) return false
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
const directory = section => section === 'users' || section === 'members'
const rowRole = (section, row) => section === 'users' ? (row.admin ? 'admin' : 'user') : row.role

function roleSummary(section, rows, selected) {
  const counts = new Map()
  for (const row of rows) {
    const role = rowRole(section, row)
    counts.set(role, (counts.get(role) || 0) + 1)
  }
  return Object.entries({ '': '全部', ...sections[section].filters }).map(([key, label]) =>
    `<button data-ac="role-filter" data-role="${key}" aria-pressed="${selected === key}"
      title="${roleDetails[key] || '查看所有角色'}"><span>${label}</span><b>${key ? counts.get(key) || 0 : rows.length}</b></button>`).join('')
}

function roleGuide(roles) {
  return `<details class="ac-guide"><summary>角色权限</summary><dl>${Object.entries(roles)
    .map(([key, label]) => `<dt>${label}</dt><dd>${roleDetails[key]}</dd>`).join('')}</dl></details>`
}

const loginFilter = `<select data-login aria-label="筛选登录方式">
  <option value="">全部登录方式</option><option value="local">密码登录</option><option value="sso">SSO</option></select>`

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
    ${directory(section) ? `<div class="ac-distribution">
      <div class="ac-roles" role="group" aria-label="按角色查看人数"></div>${roleGuide(filters)}
    </div>` : ''}
    <div class="row ac-toolbar">
      <label class="ac-search">${icon('search')}<input type="search" placeholder="${search}" aria-label="${search}"></label>
      ${isAudit(section) ? `<select aria-label="筛选操作"><option value="">全部操作</option>${Object.entries(filters)
        .map(([value, label]) => `<option value="${value}">${label}</option>`).join('')}</select>` : ''}
      ${directory(section) ? `<select data-status aria-label="筛选账号状态">
          <option value="">全部状态</option><option value="active">正常</option><option value="disabled">已停用</option>
        </select>${section === 'users' ? loginFilter : ''}
        <button class="ac-link" data-ac="reset" hidden>重置筛选</button>` : ''}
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

export function renderRows(ctx, section, rows, query, filter, page, cursor = null, { status, login } = {}) {
  if (!canView(ctx, section)) return ''
  const history = section === 'versions'
  const keyword = query.trim().toLowerCase()
  if (isAudit(section)) return auditRows(section, rows, keyword, filter, page, cursor)
  const start = page * pageSize
  const pageRows = []
  let matched = 0
  if (!filter && !status && !login && !keyword) {
    matched = rows.length
    for (let i = start; i < Math.min(start + pageSize, matched); i++) pageRows.push(i)
  } else {
    rows.forEach((row, i) => {
      if (filter && (filter === 'disabled' ? !row.disabled : rowRole(section, row) !== filter)) return
      if (status && (row.disabled ? 'disabled' : 'active') !== status) return
      if (login && (row.sso ? 'sso' : 'local') !== login) return
      if (keyword && !row.username.toLowerCase().includes(keyword) && !(history && ('v' + row.version).includes(keyword))) return
      if (matched >= start && pageRows.length < pageSize) pageRows.push(i)
      matched++
    })
  }
  if (!matched) return '<div class="ac-empty">暂无匹配记录</div>'
  const pages = Math.ceil(matched / pageSize)
  const headings = history ? ['版本', '提交人', '保存时间', '操作'] : ['用户名', '角色', '状态']
  if (!history && canManage(ctx, section)) headings.push('操作')
  return `<div class="card ac-table-wrap">
    <table class="ac-table ac-${section}">
      <thead><tr>${headings.map(h => `<th scope="col">${h}</th>`).join('')}</tr></thead>
      <tbody>${pageRows.map(i => history ? versionRow(ctx, rows[i], i) : accountRow(ctx, section, rows[i], i)).join('')}</tbody>
    </table>
  </div>${pages > 1 ? `<div class="row ac-pages">
    <span>共 ${matched} 项</span><span class="spacer"></span>
    <button class="icon-btn" data-ac="prev" aria-label="上一页" ${!page ? 'disabled' : ''}>${icon('chevron-left')}</button>
    ${page + 1} / ${pages}
    <button class="icon-btn" data-ac="next" aria-label="下一页" ${page + 1 === pages ? 'disabled' : ''}>${icon('chevron-right')}</button>
  </div>` : matched < rows.length ? `<div class="row ac-pages">匹配 ${matched} / ${rows.length} 项</div>` : ''}`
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
  return users.filter(item => {
    if (!item.id || item.disabled || joined.has(item.id)) return false
    joined.add(item.id)
    return true
  })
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
    if (action === 'remove' && user.role != null) return ctx.api(path, { method: 'DELETE', body: {} })
    if (!user.disabled && action === (user.role == null ? 'add' : 'role') && assignable(ctx).includes(fields.role)) {
      const body = action === 'add' ? { create_role: fields.role } : { role: fields.role }
      return ctx.api(path, { method: 'PUT', body })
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

const done = item => item.state === 'added' || item.state === 'exists'

// Keep completed rows on screen and out of later runs. A lost response can
// safely be retried because creation cannot overwrite an existing membership.
async function inviteMembers(ctx, jobs, role, current, progress) {
  const queue = jobs.filter(item => !done(item))
  let count = 0
  for (const item of queue) {
    if (!current() || !assignable(ctx).includes(role)) break
    progress(++count, queue.length, item.user.username)
    try {
      await changeAccess(ctx, 'members', 'add', item.user, { role })
      item.state = 'added'
    } catch (error) {
      if (error.status === 409) {
        item.state = 'exists'
        continue
      }
      item.state = 'failed'
      item.reason = {
        401: '请重新登录', 403: '没有权限', 404: '账号已停用或不存在',
        422: '请升级云端服务', 429: '请稍后重试',
      }[error.status] || '未确认成功'
      if ([401, 403, 422, 429].includes(error.status)) break
    }
  }
}

function openMemberBatch(dialog, ctx, candidates, managing, reload) {
  dialog.innerHTML = '<section class="ac-batch"></section>'
  const host = dialog.querySelector('.ac-batch')
  const find = key => host.querySelector(key)
  const selected = new Set()
  let stage = 'pick', role = 'viewer', page = 0, query = '', only = false
  let jobs = [], visible = [], running = false, stopped = false, submitted = false
  const current = () => dialog.open && managing() && !stopped
  const action = (key, label, style = 'btn', disabled = false) =>
    `<button data-batch="${key}" class="${style}" ${disabled ? 'disabled' : ''}>${label}</button>`
  const inPage = () => visible.slice(page * pageSize, (page + 1) * pageSize)
  const allChecked = () => inPage().every(i => selected.has(i))
  const project = `<bdi>${esc(ctx.meta.name)}</bdi>`

  function updateSelection() {
    find('[data-count]').textContent = '已选 ' + selected.size + ' 人'
    find('[data-batch=review]').disabled = !selected.size
    find('[data-batch=clear]').disabled = !selected.size
    find('[data-batch=page]').disabled = !visible.length
    find('[data-batch=page]').textContent = visible.length && allChecked() ? '取消本页' : '全选本页'
  }

  function drawList() {
    const picking = stage === 'pick'
    const pages = Math.ceil(visible.length / pageSize)
    page = Math.max(0, Math.min(page, pages - 1))
    const listing = inPage().map(i => {
      const user = picking ? candidates[i] : jobs[i].user
      const name = `<bdi>${esc(user.username)}</bdi>`
      if (picking) return `<label class="row">
        <input type="checkbox" data-pick="${i}" ${selected.has(i) ? 'checked' : ''}>${name}</label>`
      const { state, reason } = jobs[i]
      const result = { added: '已添加', exists: '已加入，保留原角色', failed: reason, pending: '待添加' }[state]
      return `<div class="row">${name}<small data-state="${state}">${result}</small></div>`
    }).join('')
    const list = find('.ac-candidates')
    list.innerHTML = listing || '<p class="muted">暂无匹配账号</p>'
    list.scrollTop = 0
    find('.ac-pages').innerHTML = `共 ${visible.length} 人<span class="spacer"></span>` +
      (pages > 1 ? `${action('prev', '上一页', 'ac-link', !page)} ${page + 1} / ${pages}
        ${action('next', '下一页', 'ac-link', page + 1 >= pages)}` : '')
    if (picking) updateSelection()
  }

  function refilter() {
    const keyword = query.trim().toLowerCase()
    visible = []
    candidates.forEach((user, i) => {
      if (only && !selected.has(i)) return
      if (!keyword || user.username.toLowerCase().includes(keyword)) visible.push(i)
    })
    drawList()
  }

  const list = '<div class="ac-candidates"></div><div class="row ac-pages"></div>'
  function pick() {
    stage = 'pick'
    host.innerHTML = `<h3 id="ac-title">添加成员 · ${project}</h3>
      <div class="row ac-toolbar">
        <label class="ac-search">${icon('search')}<input type="search" value="${esc(query)}" placeholder="搜索用户名" aria-label="搜索可添加的用户" autofocus></label>
        <label class="row"><input type="checkbox" name="only" ${only ? 'checked' : ''}>仅已选</label>
      </div>
      <div class="row ac-summary"><span data-count aria-live="polite"></span><span class="spacer"></span>
        ${action('page', '全选本页', 'ac-link')}${action('clear', '清空', 'ac-link')}</div>
      ${list}
      <div class="ac-grant">${roleOptions(ctx, false, { role })}<p class="muted">${roleDetails[role]}</p></div>
      <div class="row ac-footer">${action('close', '取消')}${action('review', '核对名单', 'btn primary')}</div>`
    refilter()
    find('[type=search]').oninput = event => {
      query = event.target.value
      page = 0
      refilter()
    }
  }

  function report(review) {
    stage = review ? 'review' : 'result'
    page = 0
    visible = jobs.map((_, i) => i)
    const added = jobs.filter(item => item.state === 'added').length
    const pending = jobs.filter(item => !done(item)).length
    const existing = jobs.length - pending - added
    host.innerHTML = `<h3 id="ac-title" tabindex="-1">${review ? '核对添加成员' : '添加结果'}</h3>
      <p>${project} · <strong>${roleName[role]}</strong></p>
      <p class="muted">${roleDetails[role]}</p>
      ${review ? '<p>将依次添加下列账号。已加入项目的成员保留原角色。</p>' :
        `<p role="status">已添加 ${added} 人 · 已在项目中 ${existing} 人 · 未完成 ${pending} 人</p>
         ${pending && pending < jobs.length ? '<label class="row"><input type="checkbox" name="incomplete">仅看未完成</label>' : ''}`}
      ${list}
      <div class="row ac-footer">${review
        ? action('back', '返回修改') + action('confirm', '确认添加 ' + jobs.length + ' 人', 'btn primary')
        : action('close', '完成') + (pending ? action('retry', '重试未完成的 ' + pending + ' 人', 'btn primary') : '')}</div>`
    drawList()
    find('h3').focus()
  }

  async function submit() {
    submitted = running = true
    stopped = false
    host.innerHTML = `<h3 id="ac-title">正在添加成员</h3><p role="status"></p>
      <progress aria-label="添加进度"></progress>
      <div class="row ac-footer">${action('stop', '停止后续添加')}</div>`
    const bar = find('progress')
    await inviteMembers(ctx, jobs, role, current, (i, total, username) => {
      bar.max = total
      bar.value = i - 1
      find('[role=status]').textContent = `${i} / ${total} · ${username}`
    })
    running = false
    if (!dialog.open) return
    if (!managing()) return dialog.close()
    report(false)
  }

  host.onchange = ({ target }) => {
    if (running || !managing()) return
    if (stage === 'result' && target.name === 'incomplete') {
      visible = []
      jobs.forEach((item, i) => { if (!target.checked || !done(item)) visible.push(i) })
      page = 0
      return drawList()
    }
    if (stage !== 'pick') return
    if (target.name === 'role') {
      role = target.value
      find('.ac-grant p').textContent = roleDetails[role]
    } else if (target.name === 'only') {
      only = target.checked
      page = 0
      refilter()
    } else if (target.dataset.pick != null) {
      const i = Number(target.dataset.pick)
      if (target.checked) selected.add(i)
      else selected.delete(i)
      if (only) refilter()
      else updateSelection()
    }
  }
  host.onclick = event => {
    const button = event.target.closest('button[data-batch]')
    if (!button || button.disabled) return
    const { batch } = button.dataset
    if (running) {
      if (batch === 'stop') {
        stopped = true
        button.textContent = '等待当前请求完成…'
        button.disabled = true
      }
      return
    }
    if (batch === 'close' || !managing()) return dialog.close()
    if (batch === 'prev' || batch === 'next') {
      page += batch === 'prev' ? -1 : 1
      return drawList()
    }
    if (stage === 'pick') {
      if (batch === 'page') {
        const remove = allChecked()
        for (const i of inPage()) remove ? selected.delete(i) : selected.add(i)
        if (only) refilter()
        else drawList()
      } else if (batch === 'clear') {
        selected.clear()
        only = false
        find('[name=only]').checked = false
        refilter()
      } else if (batch === 'review' && selected.size) {
        jobs = [...selected].map(i => ({ user: candidates[i], state: 'pending' }))
        report(true)
      }
    } else if (stage === 'review' && batch === 'back') {
      pick()
      find('[type=search]').focus()
    } else if ((stage === 'review' && batch === 'confirm') || (stage === 'result' && batch === 'retry')) {
      return submit()
    }
  }
  dialog.oncancel = event => { if (running) event.preventDefault() }
  dialog.onclose = () => {
    if (dialog.open) return
    dialog.onclose = dialog.oncancel = null
    dialog.replaceChildren()
    if (submitted && managing()) reload()
  }
  pick()
  dialog.showModal()
}

export function mountAccess(root, ctx, section) {
  if (!canView(ctx, section)) return
  const panel = root.querySelector('.ac-panel')
  const results = panel.querySelector('.ac-results')
  const search = panel.querySelector('[type=search]')
  const filter = isAudit(section) ? panel.querySelector('.ac-toolbar select') : null
  const roles = panel.querySelector('.ac-roles')
  const status = panel.querySelector('[data-status]')
  const login = panel.querySelector('[data-login]')
  const reset = panel.querySelector('[data-ac=reset]')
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
  let selectedRole = ''

  function draw() {
    if (reset) reset.hidden = !(search.value || selectedRole || status?.value || login?.value)
    results.innerHTML = renderRows(ctx, section, rows, search.value, filter?.value ?? selectedRole, page, cursor,
      { status: status?.value, login: login?.value })
  }
  function refilter() {
    page = 0
    draw()
  }
  search.oninput = refilter
  for (const select of [filter, status, login]) if (select) select.onchange = refilter

  function updateCount() {
    panel.querySelector('.ac-counter').textContent = rows.length + (cursor ? '+' : '')
    if (directory(section)) roles.innerHTML = roleSummary(section, rows, selectedRole)
  }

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
      updateCount()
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
      if (roles) roles.innerHTML = ''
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
    const name = `<bdi>${esc(user?.username)}</bdi>`
    let title = sections[section].add
    let content
    if (action === 'add' && !site) {
      const [data, project] = await Promise.all([ctx.api('/api/users'), ctx.api(path)])
      const managing = () => active() && canManage(ctx, section)
      if (!managing()) return
      rows = project.members
      updateCount()
      refilter()
      const candidates = memberCandidates(data.users, rows).filter(user => user.id !== accountId)
      if (!candidates.length) {
        showDialog(title, '<p>暂无可添加的用户。请联系站点管理员创建账号，或让新成员通过单点登录创建账号。</p>')
        return
      }
      return openMemberBatch(dialog, ctx, candidates, managing, load)
    } else if (action === 'add') {
      content = `<label>用户名<input name="username" required autocomplete="off" autofocus></label>
        ${passwordFields()}${roleOptions(ctx, true)}`
    } else if (action === 'role') {
      title = '修改角色'
      content = `<p>为 ${name} 分配角色</p>${roleOptions(ctx, site, user)}
        ${site ? '<p class="muted">修改站点角色后，该用户需要重新登录。</p>' : roleGuide(roleName)}`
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
      await changeAccess(ctx, section, action, user, fields)
      if (!active()) return
      ctx.toast(title + '成功', 'success')
      if (action === 'password' && user.id === ctx.user.id) {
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
    if (directory(section) && (action === 'role-filter' || action === 'reset')) {
      selectedRole = button.dataset.role || ''
      if (action === 'reset') {
        search.value = status.value = ''
        if (login) login.value = ''
        search.focus()
      }
      for (const option of roles.querySelectorAll('button')) {
        option.setAttribute('aria-pressed', option.dataset.role === selectedRole)
      }
      return refilter()
    }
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
