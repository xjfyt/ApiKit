import { esc, icon, uid, copy, markdown } from './ui.js'
import { openSchema } from './schema.js'
import { protocolTemplate } from './request.js'

const actions = {
  request: ['HTTP 接口', 'api'], quick: ['快捷请求', 'bolt'],
  graphql: ['GraphQL', 'graphql'], mcp: ['MCP HTTP', 'link'],
  model: ['数据模型', 'box'], document: ['Markdown 文档', 'file'],
  folder: ['接口目录', 'folder'], module: ['模块', 'layers'], curl: ['导入 cURL', 'terminal']
}

function modules(project) {
  return [{ id: '', name: '默认模块', folders: project.folders || [] }, ...(project.modules || [])]
}

function moduleOptions(project, selected) {
  return modules(project).map(m =>
    `<option value="${esc(m.id)}" ${m.id === selected ? 'selected' : ''}>${esc(m.name)}</option>`
  ).join('')
}

function schema(text) {
  let model
  try { model = JSON.parse(text) }
  catch (error) {
    const where = error.message.match(/line (\d+) column (\d+)/)
    throw new Error(where ? `请检查 JSON 格式（第 ${where[1]} 行，第 ${where[2]} 列）` : '请检查 JSON 格式')
  }
  if (typeof model === 'boolean') return model
  if (!model || typeof model !== 'object' || Array.isArray(model)) throw new Error('JSON Schema 的根节点应为对象或布尔值')
  const { properties, required } = model
  if (properties !== undefined && (!properties || typeof properties !== 'object' || Array.isArray(properties))) {
    throw new Error('properties 应为字段对象')
  }
  if (required !== undefined && !(Array.isArray(required) && required.every(k => typeof k === 'string'))) {
    throw new Error('required 应为字段名数组')
  }
  return model
}

// Local JSON pointers only. Never fetch a remote reference for preview or validation.
function referenced(project, tabs, name, replacement) {
  const prefix = '#/components/schemas/' + name.replaceAll('~', '~0').replaceAll('/', '~1')
  function contains(value) {
    if (!value || typeof value !== 'object') return false
    const ref = value.$ref
    if (typeof ref === 'string' && (ref === prefix || ref.startsWith(prefix + '/'))) return true
    return Object.values(value).some(contains)
  }
  function inText(text) {
    if (typeof text !== 'string' || (!text.includes('$') && !text.includes('\\u0024'))) return false
    try { return contains(JSON.parse(text)) } catch { return false }
  }
  const inRequest = item => inText(item.request_schema) || inText(item.schema)
  return contains(replacement) || Object.entries(project.models).some(([key, value]) => key !== name && contains(value))
    || project.requests?.some(inRequest)
    || tabs.some(t => t.kind === 'request' ? inRequest(t.draft) : t.kind === 'model' && t.id !== name && inText(t.draft.body))
}

export function updateResource(project, { kind, draft, id }, tabs = []) {
  const module = draft.module_id || ''
  const name = draft.name.trim()
  if (!name || /\p{Cc}/u.test(name)) throw new Error('请填写有效名称')
  if (module && !project.modules?.some(m => m.id === module)) throw new Error('所属模块已移除，请重新选择')
  if (kind === 'module') {
    if (!id || !project.modules?.some(m => m.id === id)) throw new Error('模块已移除')
    if (modules(project).some(m => m.id !== id && m.name === name)) throw new Error('模块已存在')
    const result = structuredClone(project)
    Object.assign(result.modules.find(m => m.id === id), { name, description: draft.description.trim() })
    return result
  }
  if (kind === 'document') {
    if (!project.documents?.some(d => d.id === id)) throw new Error('文档已移除')
    if (project.documents.some(d => d.id !== id && (d.module_id || '') === module && d.name === name)) {
      throw new Error('此模块已有同名文档')
    }
    const result = structuredClone(project)
    Object.assign(result.documents.find(d => d.id === id), { name, body: draft.body, module_id: module })
    return result
  }
  if (kind !== 'model' || !Object.hasOwn(project.models || {}, id)) throw new Error('模型已移除')
  if (id !== name && Object.hasOwn(project.models, name)) throw new Error('此项目已有同名模型')
  const model = schema(draft.body)
  if (id !== name && referenced(project, tabs, id, model)) throw new Error('仍有接口或模型引用此模型，请先更新 $ref')
  const result = structuredClone(project)
  delete result.models[id]
  delete result.model_modules?.[id]
  result.models = { ...result.models, [name]: model }
  if (module) result.model_modules = { ...result.model_modules, [name]: module }
  return result
}

export function removeResource(project, { kind, id, module_id }, tabs = []) {
  const result = structuredClone(project)
  if (kind === 'module') {
    const group = id && project.modules?.find(m => m.id === id)
    if (!group) throw new Error('模块已移除')
    const inGroup = item => item.module_id === id
    if (group.folders?.length || project.requests?.some(inGroup) || project.documents?.some(inGroup)
       || Object.values(project.model_modules || {}).includes(id) || tabs.some(t => inGroup(t.draft))) {
      throw new Error('模块内仍有目录、资源或已打开的草稿，请先移出或关闭')
    }
    result.modules = result.modules.filter(m => m.id !== id)
  } else if (kind === 'folder') {
    const group = module_id ? result.modules?.find(m => m.id === module_id) : result
    const child = path => path?.startsWith(id + '/')
    const inside = req => (req.module_id || '') === module_id && !req.quick && (req.folder === id || child(req.folder))
    if (group?.folders?.some(child) || project.requests?.some(inside) ||
        tabs.some(t => t.kind === 'request' && inside(t.draft))) throw new Error('请先移出目录内的资源、草稿或子目录')
    if (!group?.folders?.includes(id)) throw new Error('目录已移除')
    group.folders = group.folders.filter(path => path !== id)
  } else if (kind === 'document') {
    if (!project.documents?.some(d => d.id === id)) throw new Error('文档已移除')
    result.documents = result.documents.filter(d => d.id !== id)
  } else if (kind === 'model') {
    if (!Object.hasOwn(project.models || {}, id)) throw new Error('模型已移除')
    if (referenced(project, tabs, id)) throw new Error('仍有接口或模型引用此模型，请先更新 $ref')
    delete result.models[id]
    delete result.model_modules?.[id]
  } else {
    throw new Error('请选择资源类型')
  }
  return result
}

// Build a candidate independently. The current tree stays intact if a CAS save fails.
export function createResource(source, kind, { name, module_id = '', body, description = '' }) {
  name = name.trim()
  if (!name || /\p{Cc}/u.test(name)) throw new Error('请填写有效名称')
  const project = structuredClone(source)
  const group = module_id ? project.modules?.find(m => m.id === module_id) : project
  if (!group) throw new Error('模块已不存在，请重新选择')
  let id = name
  switch (kind) {
    case 'module':
      if (modules(project).some(m => m.name === name)) throw new Error('模块已存在')
      id = uid()
      ;(project.modules ??= []).push({ id, name, folders: [], description: description.trim() })
      break
    case 'folder': {
      const parts = name.split('/').map(part => part.trim())
      if (parts.some(part => !part)) throw new Error('请输入目录名，层级之间用 / 分隔')
      if (parts.length > 32) throw new Error('目录最多支持 32 层')
      id = parts.join('/')
      const exists = path => path === id || path?.startsWith(id + '/')
      if (group.folders?.some(exists) || project.requests?.some(r =>
        !r.quick && (r.module_id || '') === module_id && exists(r.folder))) throw new Error('目录已存在')
      ;(group.folders ??= []).push(id)
      break
    }
    case 'model': {
      if (Object.hasOwn(project.models || {}, name)) throw new Error('此项目已有同名模型')
      const model = schema(body ?? '{"type":"object","properties":{}}')
      project.models = { ...project.models, [name]: model }
      if (module_id) project.model_modules = { ...project.model_modules, [name]: module_id }
      break
    }
    case 'document':
      if (project.documents?.some(d => (d.module_id || '') === module_id && d.name === name)) {
        throw new Error('此模块已有同名文档')
      }
      id = uid()
      ;(project.documents ??= []).push({ id, name, module_id, body: body ?? `# ${name}\n\n` })
      break
    default:
      throw new Error('请选择资源类型')
  }
  return { project, id }
}

// Each request lives in exactly one module. Quick requests bypass its folder map.
// Only names and paths participate in search, never stored headers or query values.
function indexTree(project, { query = '', filter = '' }) {
  const terms = query.toLowerCase().trim().split(/\s+/)
  const matches = text => terms.every(t => text.toLowerCase().includes(t))
  const groups = new Map(modules(project).map(m => [m.id, {
    ...m, tree: folderNode('', ''), quick: [], document: [], model: []
  }]))
  for (const r of project.requests || []) {
    const group = groups.get(r.module_id || '')
    const kind = r.quick ? 'quick' : 'request'
    if (!group || (filter && filter !== kind && filter !== 'method:' + r.method)) continue
    const path = (r.url || '').split(/[?#]/, 1)[0]
    if (!matches([group.name, r.method, r.name, r.folder, path].join(' '))) continue
    if (r.quick) group.quick.push(r)
    else insertFolder(group.tree, r.folder || '', r)
  }
  for (const group of groups.values()) {
    for (const path of group.folders || []) {
      if (!filter && matches(group.name + ' ' + path)) insertFolder(group.tree, path)
    }
  }
  if (!filter || filter === 'document') for (const d of project.documents || []) {
    const group = groups.get(d.module_id || '')
    if (group && matches(group.name + ' ' + d.name)) group.document.push(d)
  }
  if (!filter || filter === 'model') for (const name of Object.keys(project.models || {})) {
    const ids = project.model_modules || {}
    const group = groups.get(Object.hasOwn(ids, name) ? ids[name] : '')
    if (group && matches(group.name + ' ' + name)) group.model.push({ name, id: name })
  }
  return groups
}

function folderNode(path, name) {
  return { path, name, dirs: new Map(), count: 0, requests: [] }
}

function insertFolder(node, path, request) {
  if (request) node.count++
  // Match the desktop limit even for old imported paths with very long tails.
  let start = 0
  for (let depth = 1; start < path.length; depth++) {
    let end = depth < 32 ? path.indexOf('/', start) : -1
    if (end < 0) end = path.length
    const key = path.slice(0, end)
    if (!node.dirs.has(key)) node.dirs.set(key, folderNode(key, path.slice(start, end)))
    node = node.dirs.get(key)
    if (request) node.count++
    start = end + 1
  }
  if (request) node.requests.push(request)
}

function renderTree({ project, library, tab, readonly }) {
  const filtering = Boolean(library.filter || library.query?.trim())
  const folded = filtering ? library.searchFolded : library.folded
  const groupHtml = []

  function leaf(kind, item, depth) {
    const selected = tab?.kind === kind && tab.id === item.id
    const title = item.name || (item.url || '').split(/[?#]/, 1)[0] || '未命名接口'
    const badge = kind === 'request'
      ? `<span class="lib-verb" data-method="${esc(item.method)}">${esc(item.method)}</span>`
      : icon(actions[kind][1], 14)
    return `<button class="lib-leaf" data-open="${kind}" data-id="${esc(item.id)}" data-depth="${depth}"
      aria-current="${selected}" title="${esc(title)}" style="--depth:${Math.min(depth, 5)}">
      ${badge}<span class="truncate">${esc(title)}</span></button>`
  }

  function branch(group, kind, title, count, depth, children, path = '') {
    const key = JSON.stringify([group.id, kind, path])
    const expanded = !folded?.has(key)
    const manage = kind === 'folder' || (kind === 'module' && group.id)
    const action = manage ? 'manage' : kind === 'module' ? 'menu' : kind
    const label = manage ? '管理' + title : '在' + title + '中新建'
    const hint = path || (kind === 'module' && group.description) || title
    const add = readonly ? '' : `<button class="icon-btn lib-inline-add" data-create="${action}"
      data-module="${esc(group.id)}" data-path="${esc(path)}"
      aria-label="${esc(label)}" title="${esc(label)}">${icon(manage ? 'more' : 'plus', 14)}</button>`
    return `<div class="lib-group lib-${kind}" style="--depth:${Math.min(depth, 5)}">
      <button data-fold="${esc(key)}" data-depth="${depth}" aria-expanded="${expanded}" title="${esc(hint)}">
        ${icon('chevron-right', 12)}${icon(actions[kind][1], 15)}
        <span class="truncate">${esc(title)}</span><small>${count || ''}</small>
      </button>${add}</div>${expanded ? children() : ''}`
  }

  function folders(group, node, depth) {
    return [...node.dirs.values()].map(dir => branch(group, 'folder', dir.name, dir.count, depth,
      () => folders(group, dir, depth + 1), dir.path)).join('') +
      node.requests.map(item => leaf('request', item, depth)).join('')
  }

  for (const group of indexTree(project, library).values()) {
    const n = group.tree.count + group.quick.length + group.document.length + group.model.length
    if (filtering && !n && !group.tree.dirs.size) continue
    groupHtml.push(branch(group, 'module', group.name, n, 0, () => {
      let result = ''
      if (!filtering || group.tree.count || group.tree.dirs.size) {
        result += branch(group, 'request', '接口', group.tree.count, 1, () => folders(group, group.tree, 2))
      }
      for (const kind of ['document', 'model', 'quick']) {
        const items = group[kind]
        if (!filtering || items.length) {
          result += branch(group, kind, kind === 'document' ? '文档' : actions[kind][0], items.length, 1,
            () => items.map(item => leaf(kind === 'quick' ? 'request' : kind, item, 2)).join(''))
        }
      }
      return result
    }))
  }
  return groupHtml.join('') || `<div class="lib-none">${icon('search', 22)}没有匹配的资源<button class="btn ghost small" data-reset>清除筛选</button></div>`
}

export function renderLibrary(ctx) {
  const { project, library, readonly } = ctx
  const methods = new Set((project.requests || []).map(r => r.method).filter(Boolean))
  const options = [['', '全部资源'], ['request', '接口'], ['quick', '快捷请求'], ['document', '文档'], ['model', '数据模型'],
    ...[...methods].map(m => ['method:' + m, m])]
  return `<section class="lib" aria-label="接口资源">
    <div class="row lib-title"><h2>接口管理</h2><span class="spacer"></span>
      <button class="icon-btn" data-fold-all title="展开或折叠所有模块" aria-label="展开或折叠所有模块">${icon('list')}</button>
      ${readonly ? '' : `<button class="icon-btn lib-new" data-create="menu" title="新建" aria-label="新建资源" aria-haspopup="dialog">${icon('plus', 18)}</button>`}
    </div>
    <div class="row lib-search">
      <label>${icon('search', 15)}<input value="${esc(library.query)}" placeholder="搜索名称、路径或方法" aria-label="搜索资源" type="search" autocomplete="off"></label>
      <label class="icon-btn${library.filter ? ' active' : ''}" title="筛选资源">${icon('filter', 15)}
        <select aria-label="筛选资源">${options.map(([value, label]) =>
          `<option value="${esc(value)}" ${value === library.filter ? 'selected' : ''}>${esc(label)}</option>`
        ).join('')}</select></label>
    </div>
    <div class="lib-tree">${renderTree(ctx)}</div>
    ${readonly ? '' : `<div class="lib-foot"><button class="btn" data-create="request">${icon('plus', 15)}新建接口</button></div>`}
  </section>`
}

export function mountLibrary(root, ctx) {
  const tree = root.querySelector('.lib-tree')
  const search = root.querySelector('.lib-search input')
  const filter = root.querySelector('.lib-search select')
  const state = ctx.library
  const activeFold = () => (state.filter || state.query?.trim()) ? 'searchFolded' : 'folded'
  tree.scrollTop = state.scroll || 0
  if (state.reveal) {
    const row = [...tree.querySelectorAll('[data-fold]')].find(b => b.dataset.fold === state.reveal)
    row?.scrollIntoView({ block: 'nearest' })
    state.reveal = null
  } else if (ctx.tab && ctx.tab.id !== state.highlighted) {
    const row = tree.querySelector('.lib-leaf[aria-current=true]')
    if (row) {
      row.scrollIntoView({ block: 'nearest' })
      state.highlighted = ctx.tab.id
    }
  }
  tree.addEventListener('scroll', () => { state.scroll = tree.scrollTop }, { passive: true })
  function update() {
    state.query = search.value
    state.filter = filter.value
    state.searchFolded = new Set()
    filter.parentElement.classList.toggle('active', !!state.filter)
    tree.innerHTML = renderTree(ctx)
    tree.scrollTop = 0
  }
  search.addEventListener('input', update)
  filter.addEventListener('change', update)
  search.addEventListener('keydown', event => {
    if (event.isComposing) return
    if (event.key === 'Enter') tree.querySelector('[data-open]')?.click()
    if (event.key === 'Escape') { search.value = ''; update() }
    if (event.key === 'ArrowDown') {
      event.preventDefault()
      tree.querySelector('[data-fold], [data-open]')?.focus()
    }
  })
  tree.addEventListener('keydown', event => {
    const target = event.target.closest('[data-fold], [data-open]')
    if (!target || !['ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(event.key)) return
    event.preventDefault()
    const rows = [...tree.querySelectorAll('[data-fold], [data-open]')]
    const index = rows.indexOf(target)
    const depth = Number(target.dataset.depth)
    const expanded = target.getAttribute('aria-expanded')
    switch (event.key) {
      case 'Home': return rows[0]?.focus()
      case 'End': return rows.at(-1)?.focus()
      case 'ArrowUp': return (rows[index - 1] || search).focus()
      case 'ArrowDown': return rows[index + 1]?.focus()
      case 'ArrowLeft':
        if (expanded === 'true') return target.click()
        return rows.slice(0, index).reverse().find(row => Number(row.dataset.depth) < depth)?.focus()
      case 'ArrowRight':
        if (expanded === 'false') return target.click()
        if (expanded === 'true' && Number(rows[index + 1]?.dataset.depth) > depth) rows[index + 1].focus()
    }
  })
  root.addEventListener('click', event => {
    const button = event.target.closest('button')
    if (!button) return
    const data = button.dataset
    if (data.open) return ctx.open(data.open, data.id)
    if (data.reset != null) {
      filter.value = search.value = ''
      update()
      search.focus()
    } else if (data.fold || data.foldAll != null) {
      const folded = state[activeFold()] ??= new Set()
      if (data.fold) {
        if (!folded.delete(data.fold)) folded.add(data.fold)
      } else {
        const keys = modules(ctx.project).map(m => JSON.stringify([m.id, 'module', '']))
        if (keys.every(key => folded.has(key))) folded.clear()
        else for (const key of keys) folded.add(key)
      }
      tree.innerHTML = renderTree(ctx)
      if (data.fold) [...tree.querySelectorAll('[data-fold]')].find(b => b.dataset.fold === data.fold)?.focus({ preventScroll: true })
    } else if (data.create && !ctx.readonly) {
      const moduleId = data.module ?? ctx.tab?.draft.module_id ?? ''
      if (data.create === 'menu' || data.create === 'manage') showCreateMenu(ctx, button, moduleId, data.path)
      else beginCreate(ctx, data.create, moduleId)
    }
  })
}

export function showCreateMenu(ctx, anchor, moduleId = '', folder = '') {
  if (ctx.readonly) return
  const menu = document.createElement('dialog')
  const rect = anchor.getBoundingClientRect()
  const group = modules(ctx.project).find(m => m.id === moduleId)
  if (!group) return ctx.toast('当前模块已移除，请重新选择', 'error')
  const manage = anchor.dataset.create === 'manage'
  const operation = folder ? '目录' : '模块'
  menu.className = 'lib-menu'
  menu.setAttribute('aria-label', '新建资源')
  const kinds = folder ? ['request', 'folder', 'graphql', 'mcp', 'curl'] : Object.keys(actions)
  menu.innerHTML = `<div><h3 class="truncate">新建 · ${esc(group.name)}${folder ? ' / ' + esc(folder) : ''}</h3>
    <div class="lib-menu-grid">${kinds.map(kind => `<button data-kind="${kind}">
      <span>${icon(actions[kind][1], 15)}</span>${actions[kind][0]}</button>`).join('')}
    ${manage && !folder ? `<button data-edit><span>${icon('edit', 15)}</span>编辑模块</button>` : ''}
    ${manage ? `<button data-remove><span>${icon('trash', 15)}</span>删除${operation}</button>` : ''}
    </div></div>`
  document.body.append(menu)
  menu.addEventListener('close', () => menu.remove(), { once: true })
  menu.addEventListener('keydown', event => {
    if (!['ArrowDown', 'ArrowUp', 'ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(event.key)) return
    const entries = [...menu.querySelectorAll('button')]
    const index = entries.indexOf(event.target)
    const next = {
      ArrowDown: Math.min(index + 2, entries.length - 1), ArrowUp: index - 2,
      ArrowLeft: index - 1, ArrowRight: index + 1, Home: 0, End: entries.length - 1,
    }
    event.preventDefault()
    entries[next[event.key]]?.focus()
  })
  menu.addEventListener('click', event => {
    if (event.target === menu) menu.close()
    const button = event.target.closest('button')
    if (!button) return
    menu.close()
    if (button.hasAttribute('data-edit')) return editModule(ctx, group)
    if (button.hasAttribute('data-remove')) {
      const resource = folder ? { kind: 'folder', id: folder, module_id: moduleId } : { kind: 'module', id: moduleId }
      return confirmRemove(ctx, resource, folder || group.name)
    }
    beginCreate(ctx, button.dataset.kind, moduleId, folder)
  })
  menu.showModal()
  menu.style.left = Math.max(8, Math.min(rect.left, innerWidth - menu.offsetWidth - 8)) + 'px'
  menu.style.top = Math.max(8, Math.min(rect.bottom + 6, innerHeight - menu.offsetHeight - 8)) + 'px'
}

function resourceDialog({ title, fields, action, submit, danger = false }) {
  const dialog = document.createElement('dialog')
  dialog.className = 'lib-dialog'
  dialog.setAttribute('aria-label', title)
  dialog.innerHTML = `<form autocomplete="off">
    <div class="row"><h2>${title}</h2><span class="spacer"></span><button class="icon-btn" type="button" aria-label="关闭">${icon('close')}</button></div>
    ${fields}
    <span role="alert"></span><div class="row"><span class="spacer"></span>
      <button type="button" class="btn" ${danger ? 'autofocus' : ''}>取消</button><button type="submit" class="btn ${danger ? 'danger' : 'primary'}">${action}</button></div></form>`
  document.body.append(dialog)
  const form = dialog.querySelector('form')
  const error = form.querySelector('[role=alert]')
  const buttons = [...form.querySelectorAll('button')]
  dialog.addEventListener('close', () => dialog.remove(), { once: true })
  dialog.addEventListener('cancel', event => { if (buttons[0].disabled) event.preventDefault() })
  for (const button of buttons) if (button.type === 'button') button.onclick = () => dialog.close()
  form.onsubmit = async event => {
    event.preventDefault()
    if (buttons[0].disabled) return
    buttons.forEach(button => { button.disabled = true })
    error.textContent = ''
    try {
      const done = await submit(Object.fromEntries(new FormData(form)))
      dialog.close()
      // Focus changes and notices (especially cURL warnings) belong to the
      // workspace, not the dismissed dialog's inert subtree.
      done()
    } catch (e) {
      error.textContent = e.message
      if (e.status === 409) dialog.close()
    } finally {
      buttons.forEach(button => { button.disabled = false })
    }
  }
  dialog.showModal()
}

function editModule(ctx, group) {
  resourceDialog({
    title: '编辑模块', action: '保存',
    fields: `<label>名称<input autofocus required name="name" value="${esc(group.name)}"></label>
      <label>描述<textarea name="description" rows="3">${esc(group.description)}</textarea></label>`,
    submit: async draft => {
      await ctx.save(updateResource(ctx.project, { kind: 'module', id: group.id, draft }))
      return () => { ctx.redraw(); ctx.toast('已保存模块', 'success') }
    }
  })
}

function confirmRemove(ctx, item, name) {
  const label = actions[item.kind][0]
  const isTab = item.kind === 'document' || item.kind === 'model'
  resourceDialog({
    title: '删除' + label, action: '删除', danger: true,
    fields: `<p>确认从当前项目删除「${esc(name)}」？${item.dirty ? '此标签中未保存的修改也会丢失。' : ''}</p>`,
    submit: async () => {
      await ctx.save(removeResource(ctx.project, item, ctx.tabs))
      return () => {
        if (isTab) ctx.closeResource(item)
        else ctx.redraw()
        ctx.toast('已删除' + label, 'success')
      }
    }
  })
}

export function importCurl(ctx, text = '', moduleId = '', folder = '') {
  if (ctx.readonly) return
  resourceDialog({
    title: '导入 cURL',
    action: '解析为草稿',
    fields: `<label>cURL 命令<textarea class="mono" name="text" spellcheck="false" autofocus required rows="7"
      placeholder="curl https://example.invalid/items">${esc(text)}</textarea></label>
      <p class="muted">命令将提交到当前服务端解析，仅生成未发送的草稿。请先移除密钥、Cookie 和私人数据。最大 64 KiB。</p>`,
    submit: async data => {
      if (new TextEncoder().encode(data.text).length > 65536) throw new Error('命令超过 64 KiB')
      const { request, warnings } = await ctx.api(`/api/projects/${encodeURIComponent(ctx.cloudId)}/import-curl`, {
        method: 'POST', body: data
      })
      return () => {
        ctx.newRequest({ ...request, module_id: moduleId, folder, quick: false })
        if (warnings?.length) ctx.toast(warnings.join(' '))
      }
    }
  })
}

const landingItems = [
  ['request', '新建 HTTP 接口'], ['model', '新建数据模型'], ['document', '新建 Markdown'], ['quick', '快捷请求']
]

export function renderLanding({ readonly, canRun }) {
  const cards = landingItems.map(([kind, label]) => {
    const contents = `${icon(actions[kind][1], 38)}<span>${readonly ? actions[kind][0] : label}</span>`
    return readonly ? `<div class="lib-tile" data-type="${kind}">${contents}</div>`
      : `<button class="lib-tile" data-type="${kind}" data-landing="${kind}">${contents}</button>`
  }).join('')
  return `<section class="lib-landing" aria-label="接口管理">
    <div class="lib-tiles">${cards}</div>
    ${readonly ? `<p class="muted">${icon('eye', 15)} ${canRun ? '从左侧选择已保存的接口进行线上调试。' : '当前项目为只读。请从左侧选择资源查看。'}</p>`
      : `<button class="btn" data-landing="curl">${icon('terminal')}导入 cURL</button>`}
  </section>`
}

export function mountLanding(root, ctx) {
  if (ctx.readonly) return
  root.addEventListener('click', event => {
    const button = event.target.closest('[data-landing]')
    if (button) beginCreate(ctx, button.dataset.landing)
  })
}

function beginCreate(ctx, kind, moduleId = '', path = '') {
  if (ctx.readonly) return
  if (kind === 'curl') return importCurl(ctx, '', moduleId, path)
  if (kind === 'graphql' || kind === 'mcp') {
    return ctx.newRequest({ ...protocolTemplate(kind), module_id: moduleId, folder: path })
  }
  if (kind === 'request' || kind === 'quick') {
    return ctx.newRequest({ module_id: moduleId, folder: path, quick: kind === 'quick' })
  }
  const title = actions[kind][0]
  const hint = kind === 'folder' ? '支持多层路径，如 商品/库存' : `${title}名称`
  resourceDialog({
    title: '新建' + title,
    action: '创建',
    fields: `<label>名称<input name="name" required autofocus value="${path ? esc(path) + '/' : ''}" placeholder="${hint}"></label>
      ${kind === 'module' ? '<label>描述<textarea name="description" rows="3" placeholder="模块用途（可选）"></textarea></label>'
        : `<label>所属模块<select name="module_id">${moduleOptions(ctx.project, moduleId)}</select></label>`}`,
    submit: async data => {
      const { project, id } = createResource(ctx.project, kind, data)
      await ctx.save(project)
      const state = ctx.library
      state.query = state.filter = ''
      state.folded?.delete(JSON.stringify([data.module_id || '', 'module', '']))
      state.folded?.delete(JSON.stringify([data.module_id || '', kind === 'folder' ? 'request' : kind, '']))
      if (kind === 'folder') for (const key of state.folded || []) {
        const [module, type, parent] = JSON.parse(key)
        if (module === data.module_id && type === 'folder' && id.startsWith(parent + '/')) state.folded.delete(key)
      }
      return () => {
        if (kind === 'model' || kind === 'document') ctx.open(kind, id)
        else {
          state.reveal = JSON.stringify(kind === 'module' ? [id, 'module', ''] : [data.module_id, 'folder', id])
          ctx.redraw()
        }
        ctx.toast(`已创建${title}「${data.name.trim()}」`, 'success')
      }
    }
  })
}

function modelPreview(text) {
  let model
  try { model = schema(text) }
  catch (error) {
    return `<div class="row lib-error">${icon('alert')}${esc(error.message)}</div>`
  }
  if (typeof model === 'boolean') return model ? '允许任意值' : '不接受任何值'
  const rows = []
  const typeOf = item => {
    if (typeof item === 'boolean') return item ? 'any' : 'never'
    if (typeof item?.$ref === 'string') return item.$ref
    if (Array.isArray(item?.type)) return item.type.filter(t => typeof t === 'string').join(' | ')
    if (typeof item?.type === 'string') return item.type
    return item?.properties ? 'object' : item?.items ? 'array' : 'any'
  }
  function visit(node, depth) {
    if (depth > 12 || rows.length >= 500) return
    const required = new Set(Array.isArray(node?.required) ? node.required : [])
    const fields = node?.properties
    if (fields && typeof fields === 'object' && !Array.isArray(fields)) {
      for (const [name, item] of Object.entries(fields)) {
        if (rows.length >= 500) break
        rows.push(`<tr><td style="padding-left:${10 + depth * 12}px"><code>${esc(name)}</code>
          ${required.has(name) ? '<em>必填</em>' : ''}</td><td>${esc(typeOf(item))}</td>
          <td>${typeof item?.description === 'string' ? esc(item.description) : ''}</td></tr>`)
        visit(item, depth + 1)
      }
    }
    if (node?.items) visit(node.items, depth + 1)
  }
  visit(model, 0)
  const desc = typeof model.description === 'string' ? esc(model.description) : ''
  return `<div class="lib-schema"><span>${esc(typeOf(model))}</span>${desc}</div>
    ${rows.length ? `<table><thead><tr><th>字段</th><th>类型</th><th>说明</th></tr></thead>
      <tbody>${rows.join('')}</tbody></table>${rows.length === 500 ? '<p class="muted">仅预览前 500 个字段</p>' : ''}`
      : '<p class="muted">未声明字段</p>'}`
}

function preview(kind, body) {
  return kind === 'model' ? modelPreview(body) : markdown(body)
}

export { beginCreate, preview as resourcePreview }

export function renderResource({ project, tab, readonly }) {
  const { kind, draft } = tab
  const mode = tab.resourceMode || (readonly ? 'preview' : 'split')
  const modes = [['edit', readonly ? '源码' : '编辑'], ['split', '分栏'], ['preview', '预览']]
  const model = kind === 'model'
  const label = model ? 'JSON Schema' : 'Markdown'
  return `<section class="lib-editor" data-mode="${mode}">
    <div class="row lib-toolbar">
      ${icon(actions[kind][1], 19)}
      <input aria-label="名称" data-field="name" autocomplete="off" value="${esc(draft.name)}" ${readonly ? 'readonly' : ''}>
      <select aria-label="所属模块" data-field="module_id" ${readonly ? 'disabled' : ''}>${moduleOptions(project, draft.module_id)}</select>
      <span class="spacer"></span>${readonly ? '<small class="muted">只读</small>'
        : `<button data-save-resource class="btn primary">${icon('save')}保存</button>`}
    </div>
    <div class="row lib-toolbar lib-view">
      <strong>${label}</strong>
      <span class="spacer"></span>
      ${model && !readonly ? `<button class="btn ghost small" data-visual-model>${icon('box', 14)}可视化编辑</button><button class="btn ghost small" data-format-model>${icon('braces', 14)}格式化</button>` : ''}
      <button class="icon-btn" data-copy-resource aria-label="复制原文" title="复制原文">${icon('copy', 15)}</button>
      ${readonly ? '' : `<button class="icon-btn" data-remove-resource aria-label="删除资源" title="删除资源">${icon('trash', 15)}</button>`}
      <div class="lib-modes">${modes.map(([key, name]) =>
        `<button aria-pressed="${mode === key}" data-mode="${key}">${name}</button>`).join('')}</div>
    </div>
    <div class="lib-split">
      <textarea class="mono" aria-label="${label} 源码" data-field="body" spellcheck="false" ${readonly ? 'readonly' : ''}>${esc(draft.body)}</textarea>
      <div class="lib-preview" aria-label="预览">${preview(kind, draft.body)}</div>
    </div>
  </section>`
}

export function mountResource(root, ctx) {
  const { tab, readonly } = ctx
  const editor = root.querySelector('.lib-editor')
  const viewer = root.querySelector('.lib-preview')
  const area = editor.querySelector('textarea')
  let timer
  function refresh() {
    if (root.isConnected && editor.dataset.mode !== 'edit') viewer.innerHTML = preview(tab.kind, tab.draft.body)
  }
  if (!readonly) for (const field of editor.querySelectorAll('[data-field]')) {
    field.addEventListener('input', () => {
      tab.draft[field.dataset.field] = field.value
      ctx.dirty()
      if (field === area) {
        clearTimeout(timer)
        timer = setTimeout(refresh, 120)
      }
    })
  }
  root.addEventListener('click', async event => {
    const button = event.target.closest('button')
    if (!button) return
    const action = button.dataset
    try {
      if (action.mode) {
        tab.resourceMode = editor.dataset.mode = action.mode
        for (const b of editor.querySelectorAll('button[data-mode]')) {
          b.setAttribute('aria-pressed', String(b === button))
        }
        refresh()
      } else if (action.copyResource != null) {
        await copy(tab.draft.body)
        ctx.toast('已复制原文', 'success')
      } else if (!readonly && tab.kind === 'model' && action.visualModel != null) {
        const source = tab.draft.body || ''
        openSchema({ source, title: '数据模型', readonly, apply: text => {
          if (!editor.isConnected || area.value !== source) throw new Error('模型已切换或变更，请重新打开')
          area.value = text
          area.dispatchEvent(new Event('input', { bubbles: true }))
        } })
      } else if (!readonly && action.formatModel != null) {
        area.value = JSON.stringify(schema(tab.draft.body), null, 2)
        area.dispatchEvent(new Event('input'))
      } else if (!readonly && action.removeResource != null) {
        const name = tab.kind === 'model' ? tab.id : ctx.project.documents.find(d => d.id === tab.id)?.name
        confirmRemove(ctx, tab, name || tab.draft.name)
      } else if (!readonly && action.saveResource != null) {
        await ctx.saveResource()
      }
    } catch (e) { ctx.toast(e.message, 'error') }
  })
}
