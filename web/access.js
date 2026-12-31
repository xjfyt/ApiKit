import { esc, icon } from './ui.js'

const sections = {
  users: {
    title: '用户管理', add: '新建用户', search: '搜索用户名',
    note: '管理员可以维护站点账号。每个项目的访问权限由项目所有者分配。',
    filters: { admin: '管理员', user: '普通用户', disabled: '已停用' },
  },
  members: {
    title: '项目成员', add: '添加成员', search: '搜索成员',
    note: '所有者管理成员。编辑者可以修改项目和运行测试，查看者仅可浏览项目。',
    filters: { owner: '所有者', editor: '编辑者', viewer: '查看者' },
  },
  versions: {
    title: '版本历史', search: '搜索版本号或提交人',
    note: '云端保留最近 100 个项目快照。恢复历史内容会创建一个新版本。',
  },
}
const projectPath = ctx => '/api/projects/' + encodeURIComponent(ctx.meta.id)
const canView = (ctx, section) => section === 'users' ? ctx.user.admin : !!ctx.meta
const canManage = (ctx, section) => section === 'users' ? ctx.user.admin : ctx.meta?.role === 'owner'
const pageSize = 25

export function renderAccess(ctx, section) {
  const { title, add, search, note, filters } = sections[section]
  if (!canView(ctx, section)) {
    return `<div class="ac-empty">${icon('lock')} ${section === 'users' ? '仅站点管理员可管理用户' : '请先打开项目'}</div>`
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
      ${filters ? `<select aria-label="筛选角色"><option value="">全部角色</option>${Object.entries(filters)
        .map(([value, label]) => `<option value="${value}">${label}</option>`).join('')}</select>` : ''}
    </div>
    <div class="ac-results"><div class="ac-empty" role="status">正在载入…</div></div>
    <dialog class="ac-dialog" aria-labelledby="ac-title"></dialog>
  </section>`
}

function accountRow(ctx, section, user, index) {
  const site = section === 'users'
  const self = user.id === ctx.user.id
  const role = site ? (user.admin ? '管理员' : '普通用户') : sections.members.filters[user.role]
  const enabled = !user.disabled
  const elevated = site ? user.admin : user.role === 'owner'
  const editable = canManage(ctx, section) && (site ? !self : user.role !== 'owner')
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

export function renderRows(ctx, section, rows, query, filter, page) {
  const history = section === 'versions'
  const keyword = query.trim().toLowerCase()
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
    modules: '模块', documents: '文档', requests: '接口', datasets: '测试数据', scenarios: '场景',
  })) {
    for (const item of project[key] ?? []) put(kind, item.id, item.name || item.url, item)
  }
  for (const [name, schema] of Object.entries(project.models ?? {})) {
    const module_id = Object.hasOwn(project.model_modules ?? {}, name) ? project.model_modules[name] : ''
    put('数据模型', name, name, { schema, module_id })
  }
  return map
}

export function compareProjects(current, snapshot) {
  const before = resources(current)
  const after = resources(snapshot)
  const changes = []
  for (const key of new Set([...before.keys(), ...after.keys()])) {
    const prev = before.get(key)
    const next = after.get(key)
    if (prev && next && JSON.stringify(prev.value) === JSON.stringify(next.value)) continue
    const { kind, name } = next || prev
    const type = kind === '接口' && (next || prev).value.quick ? '快捷请求' : kind
    changes.push({ kind: type, name, action: !prev ? '新增' : !next ? '移除' : '修改' })
  }
  return changes
}

function previewHtml(ctx, selected) {
  const project = selected.project
  const changes = compareProjects(ctx.project, project)
  const title = `从 v${esc(ctx.meta.version)} 到 v${esc(selected.version)} `
  return `<div class="ac-snapshot">
    <strong>${esc(project.name)}</strong>
    <p class="muted">${project.requests.length} 个请求 · ${project.documents.length} 篇文档 · ${Object.keys(project.models).length} 个模型 · ${project.scenarios.length} 个场景</p>
    ${selected.version !== ctx.meta.version ? `<h4>${changes.length ? title + '的资源变化' : '资源内容与当前版本一致'}</h4>
      <ul>${changes.slice(0, 120).map(change => `<li>
        <span class="ac-tag" data-kind="${change.action}">${change.action}</span>
        <span>${change.kind}</span><bdi class="truncate">${esc(change.name)}</bdi>
      </li>`).join('')}</ul>${changes.length > 120 ? '<p>仅显示前 120 项变化，完整内容见下方快照。</p>' : ''}` : ''}
    <details><summary>查看项目快照 JSON</summary><pre tabindex="0"></pre></details>
  </div>`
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

function roleOptions(site, user) {
  const options = site ? { user: '普通用户', admin: '管理员' } : { viewer: '查看者', editor: '编辑者' }
  const role = site ? (user?.admin ? 'admin' : 'user') : user?.role
  return `<label>${site ? '站点' : '项目'}角色<select name="role">${Object.entries(options).map(([value, title]) =>
    `<option value="${value}" ${role === value ? 'selected' : ''}>${title}</option>`).join('')}</select></label>`
}

// The server is authoritative. Keep the UI paths equally restrictive and send
// only the field being edited, preserving concurrent changes to other fields.
export async function changeAccess(ctx, section, action, user, fields) {
  if (section === 'members' && canManage(ctx, section) && user?.id && user.id !== ctx.user.id && user.role !== 'owner') {
    const path = projectPath(ctx) + '/members/' + encodeURIComponent(user.id)
    if (action === 'remove') return ctx.api(path, { method: 'DELETE', body: {} })
    if (!user.disabled && ['role', 'add'].includes(action) && ['viewer', 'editor'].includes(fields.role)) {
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
  const path = site ? '/api/users' : projectPath(ctx) + '/' + section
  const projectId = ctx.meta?.id
  const accountId = ctx.user.id
  const active = () => panel.isConnected && ctx.user?.id === accountId && ctx.meta?.id === projectId
  let rows = []
  let page = 0
  let busy = false

  function draw() {
    results.innerHTML = renderRows(ctx, section, rows, search.value, filter?.value, page)
  }
  function refilter() {
    page = 0
    draw()
  }
  search.oninput = refilter
  if (filter) filter.onchange = refilter

  async function load() {
    busy = true
    reload.disabled = true
    if (add) add.disabled = true
    try {
      const data = await ctx.api(path)
      if (!active()) return
      rows = data[section]
      panel.querySelector('.ac-counter').textContent = rows.length
      if (add) add.disabled = false
      refilter()
    } catch (error) {
      rows = []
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
      if (!onSubmit || saving || !active()) return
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
        ${roleOptions(false)}<p class="muted">查看者可以浏览项目。编辑者还可以修改项目和运行线上测试。</p>`
    } else if (action === 'add') {
      content = `<label>用户名<input name="username" required autocomplete="off" autofocus></label>
        ${passwordFields()}${roleOptions(true)}`
    } else if (action === 'role') {
      title = '修改角色'
      content = `<p>为 ${name} 分配角色</p>${roleOptions(site, user)}
        <p class="muted">${site ? '修改站点角色后，该用户需要重新登录。' : '编辑者可以修改项目内容和运行线上测试。'}</p>`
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
    const selected = await ctx.api(path + '/' + encodeURIComponent(version))
    if (!active()) return
    if (selected.id !== projectId || selected.version !== version) throw new Error('项目或版本不匹配，请刷新后重试')
    const baseline = ctx.meta.version
    const outdated = rows.some(row => row.version > ctx.meta.version)
    const restore = !ctx.readonly && ['owner', 'editor'].includes(ctx.meta.role) && !outdated && version < ctx.meta.version
    const warning = outdated ? '<p class="ac-danger">云端已有新版本。请重新打开项目后再恢复。</p>' : ''
    showDialog('项目快照 · v' + version, warning + previewHtml(ctx, selected), restore ? '恢复此版本' : '', () => {
      showDialog('确认恢复版本', `<p>将项目「${esc(ctx.meta.name)}」的内容替换为 v${esc(version)}，并创建一个新版本。其他成员同步后将看到这些变化。</p>`,
        '确认恢复', () => {
          if (ctx.readonly || ctx.meta.version !== baseline) throw new Error('当前项目已变更，请重新查看差异后再恢复')
          return ctx.restore(selected.project)
        }, true)
      // Hand off to the confirmation form without closing the dialog.
    })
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
    if (action === 'prev' || action === 'next') {
      page += action === 'prev' ? -1 : 1
      draw()
      return
    }
    busy = true
    button.disabled = true
    try {
      const row = rows[button.dataset.index]
      if (action === 'preview') await preview(row)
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
