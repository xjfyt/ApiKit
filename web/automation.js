// Browser automation uses the same string-valued data and request IDs as the Rust runner.
// Keep unfinished text per tab. Only validated snapshots can be saved or executed.
import { esc, icon, uid } from './ui.js'

function readCSV(text) {
  const records = []
  let fields = [], field = '', quoted = false, justClosed = false
  for (let i = 0; i <= text.length; i++) {
    const c = text[i]
    if (quoted) {
      if (c === undefined) throw Error('CSV 的引号未闭合')
      if (c !== '"') field += c
      else if (text[i + 1] === '"') { field += '"'; i++ }
      else { quoted = false; justClosed = true }
      continue
    }
    if (c === ',' || c === '\r' || c === '\n' || c === undefined) {
      if (c === ',' || fields.length || field || justClosed) fields.push(field)
      field = ''
      justClosed = false
      if (c !== ',' && fields.length) {
        records.push(fields)
        fields = []
        if (records.length > 10001) throw Error('数据集最多 10,000 行')
      }
      if (c === '\r' && text[i + 1] === '\n') i++
    } else if (justClosed) throw Error('请检查 CSV 的引号和分隔符')
    else if (c === '"' && !field) quoted = true
    else field += c
  }
  const header = records.shift()?.map(key => key.trim())
  if (!header || header.includes('') || new Set(header).size !== header.length) {
    throw Error('CSV 列名不能为空或重复')
  }
  if (!records.length) throw Error('CSV 表头下方至少需要一行数据')
  return records.map((row, i) => {
    if (row.length !== header.length) throw Error('CSV 第 ' + (i + 2) + ' 行的列数不匹配')
    return Object.fromEntries(header.map((key, column) => [key, row[column]]))
  })
}

export function parseDataset(input) {
  const text = input.replace(/^\uFEFF/, '')
  if (!text.trim()) return []
  if (new TextEncoder().encode(text).length > 8388608) throw Error('数据集最大 8 MiB')
  if (!/^\s*[\[{]/.test(text)) return readCSV(text)
  let json
  try { json = JSON.parse(text) } catch { throw Error('请检查 JSON 的括号、双引号和逗号') }
  const rows = Array.isArray(json) ? json : [json]
  if (!rows.length || rows.length > 10000) throw Error('JSON 数据集需要 1 至 10,000 行')
  return rows.map((row, index) => {
    if (!row || typeof row !== 'object' || Array.isArray(row)) {
      throw Error('第 ' + (index + 1) + ' 条数据必须是 JSON 对象')
    }
    const fields = Object.entries(row).map(([key, value]) =>
      [key.trim(), typeof value === 'string' ? value : JSON.stringify(value)])
    const names = fields.map(([key]) => key)
    if (names.includes('') || new Set(names).size !== names.length) {
      throw Error('第 ' + (index + 1) + ' 条数据的字段名为空或重复')
    }
    return Object.fromEntries(fields)
  })
}

export function validateRun(project, scene) {
  if (!scene.steps.length) throw Error('请先添加测试步骤')
  const ids = new Set(project.requests.map(request => request.id))
  if (scene.steps.some(id => !ids.has(id))) throw Error('有步骤引用了已删除的接口，请重新添加')
  let count = scene.data?.length || 1
  if (scene.dataset_id) {
    const datasets = (project.datasets || []).filter(data => data.id === scene.dataset_id)
    if (datasets.length !== 1) throw Error('找不到唯一的静态数据集，请重新选择')
    count = datasets[0].rows.length
    if (!count) throw Error('静态数据集为空，请先添加数据')
  }
  const steps = count * scene.steps.length
  if (steps > 100) throw Error(`当前共 ${steps} 步，网页端每次最多执行 100 步`)
  return steps
}

function moveStep(tab, from, to) {
  const steps = tab.draft.steps
  if (!Number.isInteger(from) || !Number.isInteger(to) || from === to ||
      from < 0 || from >= steps.length || to < 0 || to >= steps.length) return
  steps.splice(to, 0, steps.splice(from, 1)[0])
  tab.dirty = true
}

export async function runScenario(ctx, scene) {
  if (!ctx.canRun || ctx.readonly) throw Error('仅项目所有者或编辑者可运行测试')
  if (!ctx.origins?.length) throw Error('请先在服务端配置允许测试的公网来源')
  validateRun(ctx.project, scene)
  return ctx.api(`/api/projects/${encodeURIComponent(ctx.meta.id)}/execute`, {
    method: 'POST', body: { scenario_id: scene.id, version: ctx.meta.version },
  })
}

const type = {
  scene: { list: 'scenarios', name: '场景用例', icon: 'test', create: '新建场景用例' },
  data: { list: 'datasets', name: '测试数据', icon: 'database', create: '新建测试数据（静态）' },
  report: { list: 'reports', name: '运行报告', icon: 'history' },
}
const disabled = condition => condition ? ' disabled' : ''
const jsonText = rows => rows?.length ? JSON.stringify(rows, null, 2) : ''
const shortTime = report => new Date(report.created * 1000).toLocaleString('zh-CN', { hour12: false })
const active = state => state.tabs.find(tab => tab.id === state.id && tab.kind === state.kind)
const byId = (project, kind, id) => project[type[kind].list]?.find(item => item.id === id)
const edited = (state, kind, id) => state.tabs.find(tab => tab.kind === kind && tab.id === id && tab.dirty)
const allOf = (ctx, kind) => kind === 'report' ? ctx.automation.reports : (ctx.project[type[kind].list] || [])
const glyph = (kind, size = 16) => `<span class="au-glyph au-${kind}">${icon(type[kind].icon, size)}</span>`
const tool = (action, label, svg, attr = '') =>
  `<button type="button" class="icon-btn" title="${label}" aria-label="${label}" data-au="${action}"${attr}>${icon(svg)}</button>`
const ref = (kind, id) => `data-kind="${kind}" data-id="${esc(id)}"`
const fuzzy = (value, query) => value?.toLowerCase().includes(query.trim().toLowerCase())

function tree(ctx) {
  const { query, kind: current, id } = ctx.automation
  return Object.entries(type).map(([kind, config]) => {
    if (ctx.automation.filter && ctx.automation.filter !== kind) return ''
    const items = allOf(ctx, kind).filter(item =>
      fuzzy(item.name, query) || fuzzy(item.folder, query))
    const groups = new Map()
    for (const item of items) {
      const key = kind === 'scene' ? item.folder || '' : ''
      if (!groups.has(key)) groups.set(key, [])
      const selected = kind === current && item.id === id
      const meta = kind === 'report' ? shortTime(item) : kind === 'scene' ? item.steps.length + ' 步' : item.rows.length + ' 行'
      const lead = kind === 'report'
        ? `<span class="${item.passed ? 'au-ok' : 'au-bad'}">${icon(item.passed ? 'check' : 'alert')}</span>`
        : glyph(kind)
      groups.get(key).push(`<button data-au="open" ${ref(kind, item.id)} aria-current="${selected}" class="au-item" title="${esc(item.name)}">
        ${lead}<span class="truncate">${esc(item.name)}${kind === 'report' ? `<small>${esc(meta)}</small>` : ''}</span>
        ${kind !== 'report' ? `<small>${meta}</small>` : ''}
      </button>`)
    }
    const entries = [...groups].map(([key, rows]) => key
      ? `<details open class="au-group"><summary>${icon('folder')}<span class="truncate">${esc(key)}</span></summary>${rows.join('')}</details>`
      : rows.join('')).join('')
    return `<details open class="au-group">
      <summary>${icon('chevron-down', 14)}${config.name}<small>${items.length}</small></summary>
      ${entries || `<div class="au-hint">${query ? '没有匹配项' : '暂无' + config.name}</div>`}
    </details>`
  }).join('')
}

function newButtons(ctx) {
  return ['scene', 'data'].map(kind =>
    `<button class="au-create" data-au="new-${kind}"${disabled(ctx.readonly)}>
      ${glyph(kind, 38)}<span>${type[kind].create}</span>
    </button>`).join('')
}

function tabBar(ctx) {
  const state = ctx.automation
  return `<div class="au-tabbar">
    ${state.tabs.map(tab => `<div class="au-tab${active(state) === tab ? ' au-active' : ''}">
      <button class="row" data-au="open" ${ref(tab.kind, tab.id)}>${glyph(tab.kind)}
        <span class="truncate" data-tab-name>${esc(tab.draft.name || type[tab.kind].name)}</span>
        <i class="au-dot" ${tab.dirty ? '' : 'hidden'}></i>
      </button>
      ${tool('close', '关闭标签', 'close', ' ' + ref(tab.kind, tab.id) + disabled(tab.busy))}
    </div>`).join('')}
    ${tool('home', '新建测试', 'plus', disabled(ctx.readonly))}
  </div>`
}

function picker(project, query = '') {
  const found = project.requests.filter(r => fuzzy([r.method, r.name, r.url, r.folder].join(' '), query))
  if (!found.length) return '<div class="au-hint">没有匹配的已保存接口</div>'
  return found.slice(0, 120).map(request => `<button class="au-option row" data-au="add" data-id="${esc(request.id)}">
    ${method(request)}<span class="truncate">${esc(request.name || request.url)}</span>
    <small class="truncate">${esc(request.url)}</small>${icon('plus', 14)}
  </button>`).join('') + (found.length > 120 ? '<div class="au-hint">仅显示前 120 项，可继续搜索缩小范围</div>' : '')
}

function method(r) {
  return `<b class="au-method" data-method="${esc(r.method)}">${esc(r.method)}</b>`
}

function stepsPanel(ctx, tab, locked) {
  const requests = new Map(ctx.project.requests.map(r => [r.id, r]))
  const steps = tab.draft.steps
  const controls = (i) => `data-index="${i}"`
  return `<div class="au-tools row">
    <strong>测试步骤</strong><span class="muted">${steps.length}</span><span class="spacer"></span>
    <button class="btn small" data-au="pick"${disabled(locked)}>${icon(tab.picker ? 'close' : 'plus', 14)}${tab.picker ? '收起接口' : '添加接口'}</button>
  </div>
  ${tab.picker ? `<section class="card au-picker">
    <div class="au-search">${icon('search')}<input data-field="pick" placeholder="按名称、地址或方法搜索" aria-label="搜索已保存接口"></div>
    <div class="au-options">${picker(ctx.project)}</div>
  </section>` : ''}
  <div class="au-steps">${steps.map((id, i) => {
    const r = requests.get(id)
    return `<section class="au-step card row" data-step="${i}">
      <strong class="au-index"${locked ? '' : ' draggable="true" title="拖动调整步骤顺序"'}>${i + 1}</strong>
      ${r ? `${method(r)}<button class="au-link truncate" data-au="request" data-id="${esc(id)}" title="查看接口和断言">${esc(r.name || r.url)}</button>
        <small class="au-url truncate" title="${esc(r.url)}">${esc(r.url)}</small>
        <small>${r.rules?.length ? r.rules.length + ' 条规则' : '默认 2xx'}</small>`
        : '<span class="au-bad">接口已删除</span><span class="spacer"></span>'}
      ${locked ? '' : [
        tool('up', '上移', 'arrow-up', ' ' + controls(i) + disabled(i === 0)),
        tool('down', '下移', 'arrow-down', ' ' + controls(i) + disabled(i + 1 === steps.length)),
        tool('remove', '移除步骤', 'close', ' ' + controls(i)),
      ].join('')}
    </section>`
  }).join('') || `<div class="au-empty-steps">
    ${icon('list', 28)}<strong>暂无测试步骤</strong>
    ${!ctx.project.requests.length && !locked ? '<button class="btn" data-au="new-request">新建 HTTP 接口</button>' : '<span>按顺序添加已保存的接口，点击名称可查看断言。</span>'}
  </div>`}</div>`
}

function preview(text, staticData = false) {
  let rows
  try { rows = parseDataset(text) }
  catch (err) { return `<div class="au-bad" role="alert">${esc(err.message)}</div>` }
  if (!rows.length) return staticData ? '请添加至少一行测试数据' : '留空时运行一轮，不额外传入数据。'
  const sample = rows.slice(0, 8)
  const keys = [...new Set(sample.flatMap(row => Object.keys(row)))].slice(0, 12)
  return `<div>共 ${rows.length} 行 · 预览前 ${sample.length} 行</div>
    <table><thead><tr><th>#</th>${keys.map(key => `<th>${esc(key)}</th>`).join('')}</tr></thead>
    <tbody>${sample.map((row, i) => `<tr><td>${i + 1}</td>${keys.map(key =>
       `<td>${esc(Object.hasOwn(row, key) ? row[key].slice(0, 160) : '—')}</td>`).join('')}</tr>`).join('')}</tbody></table>`
}

function dataPanel(ctx, tab, locked) {
  const scene = tab.kind === 'scene' ? tab.draft : null
  const bound = scene?.dataset_id
  const dataset = bound && byId(ctx.project, 'data', bound)
  const select = scene ? `<div class="row au-tools">
    <strong>数据来源</strong><select data-field="source" aria-label="数据来源"${disabled(locked)}>
      <option value="">场景内数据</option>
      ${bound && !dataset ? `<option value="${esc(bound)}" selected>已删除的数据集</option>` : ''}
      ${(ctx.project.datasets || []).map(d =>
        `<option value="${esc(d.id)}" ${d.id === bound ? 'selected' : ''}>${esc(d.name)} · ${d.rows.length} 行</option>`).join('')}
    </select>
    ${dataset ? '<button class="btn small" data-au="source">查看数据集</button>' : ''}
  </div>` : ''
  if (bound) return select + (dataset
    ? `${edited(ctx.automation, 'data', bound) ? '<p class="au-bad">预览为已保存数据，运行前请先保存该数据集的修改。</p>' : ''}
       ${tab.text.trim() ? '<p class="muted">场景内数据将随场景保存，本次运行只使用所选静态数据集。</p>' : ''}
       <div class="au-preview">${preview(jsonText(dataset.rows), true)}</div>`
    : '<span class="au-bad">请重新选择数据来源</span>')
  return `${select}
    <div class="row au-tools"><strong>JSON / CSV</strong><span class="spacer"></span>
      <button class="btn small" data-au="format"${disabled(locked)}>${icon('braces', 14)}格式化为 JSON</button>
    </div>
    <p class="muted">首行为 CSV 列名，或粘贴 JSON 对象数组。用 <code>{{字段名}}</code> 引用每行的值。请勿填入密钥。</p>
    <textarea class="mono au-data-input" data-field="text" spellcheck="false" aria-label="测试数据" placeholder="sku,quantity&#10;A17,2&#10;B32,1"${locked ? ' readonly' : ''}>${esc(tab.text)}</textarea>
    <div class="au-preview" aria-live="polite">${preview(tab.text, !scene)}</div>`
}

function renderReport(ctx, tab) {
  const report = tab.draft
  const scene = report.scene_id && byId(ctx.project, 'scene', report.scene_id)
  const count = report.steps.length
  const pass = report.steps.filter(s => s.state === 'pass').length
  const skip = report.steps.filter(s => ['skip', 'cancelled'].includes(s.state)).length
  const labels = { pass: '通过', skip: '跳过', error: '错误', fail: '失败', cancelled: '已取消' }
  const elapsed = report.steps.reduce((sum, step) => sum + step.elapsed_ms, 0)
  return `<div class="row au-tools">
      <strong class="${report.passed ? 'au-ok' : 'au-bad'}">${report.passed ? '全部通过' : '未通过'}</strong>
      <span class="truncate">${esc(report.name)}</span><span class="spacer"></span>
      ${scene ? `<button class="btn" data-au="open" ${ref('scene', scene.id)}>${icon('test')}查看场景</button>` : ''}
      <button class="btn" data-au="download">${icon('download')}导出报告</button>
    </div>
    <div class="card au-stats">
      <div class="row">
        <span class="au-ok">通过 ${pass}</span>
        <span class="au-bad">失败 ${count - pass - skip}</span>
        <span>跳过 ${skip}</span><span class="spacer"></span>
        <span>步骤耗时合计 ${Number(elapsed)} ms</span>
      </div>
      <div class="au-progress"><i style="width:${pass * 100 / (count || 1)}%"></i><i style="width:${(count - pass - skip) * 100 / (count || 1)}%"></i></div>
      <small>${esc(shortTime(report))} · 本次会话保留最近 20 份报告</small>
    </div>
    <div class="au-tools row"><strong>执行明细</strong><span class="spacer"></span>
      <label class="row"><input type="checkbox" data-field="failed" ${tab.failed ? 'checked' : ''}>仅看失败</label>
    </div>
    ${report.steps.filter(s => !tab.failed || ['fail', 'error'].includes(s.state)).map(s => {
      const fail = ['fail', 'error'].includes(s.state)
      return `<details class="card au-result"${fail ? ' open' : ''}>
        <summary><small>第 ${Number(s.row) + 1} 行 · 步骤 ${Number(s.step) + 1}</small>
          <strong class="truncate">${esc(s.name)}</strong><span class="spacer"></span>
          <small>${s.status ? 'HTTP ' + esc(s.status) : ''} · ${esc(s.elapsed_ms)} ms</small>
          <b class="${fail ? 'au-bad' : s.state === 'pass' ? 'au-ok' : 'muted'}">${esc(labels[s.state] || s.state)}</b>
          ${icon('chevron-down', 14)}
        </summary>
        ${s.error ? `<p>${esc(s.error)}</p>` : ''}
        ${s.checks?.map(check => `<div class="au-check">
          <b class="${check.passed ? 'au-ok' : 'au-bad'}">${icon(check.passed ? 'check' : 'close', 14)} ${esc(check.label)}</b>
          <span>预期 ${esc(check.expected)}</span><span>实际 ${esc(check.actual)}</span>
        </div>`).join('') || (s.error ? '' : '<p>无断言记录</p>')}
      </details>`
    }).join('') || '<p class="muted">没有失败的步骤</p>'}`
}

function renderEditor(ctx, tab) {
  const locked = ctx.readonly || tab.busy
  const d = tab.draft
  const scene = tab.kind === 'scene'
  const available = ctx.canRun && ctx.origins?.length
  return `<div class="au-title row">
      ${glyph(tab.kind, 22)}
      <input data-field="name" aria-label="名称" placeholder="填写${type[tab.kind].name}名称" value="${esc(d.name)}"${disabled(locked)}>
      <span class="spacer"></span>
      ${ctx.readonly ? '<small>只读</small>' : `
        ${tool('duplicate', '创建副本', 'copy', disabled(locked))}
        ${tab.fresh ? '' : tool('delete', '删除', 'trash', disabled(locked))}
        <button class="btn${scene ? '' : ' primary'}" data-au="save"${disabled(locked || !tab.dirty)}>${icon('save')}保存</button>
        ${scene ? `<button class="btn primary" data-au="run"${disabled(locked || !available)}>
          ${icon('play')}${tab.busy === 'run' ? '运行中…' : tab.dirty ? '保存并运行' : '运行'}
        </button>` : ''}`}
    </div>
    ${scene ? `
      <div class="row au-meta">
        <label class="row">${icon('folder')}<input aria-label="场景目录" data-field="folder" value="${esc(d.folder)}" placeholder="未分组"${disabled(locked)}></label>
        <button class="truncate" data-act="origins" title="查看线上调试范围">${icon('globe', 14)} ${ctx.origins?.length || 0} 个允许的公网来源</button>
        <span class="spacer"></span>
        <label class="row" title="某行失败后跳过后续所有数据行"><input type="checkbox" data-field="stop" ${d.stop_on_fail ? 'checked' : ''}${disabled(locked)}>失败后停止场景</label>
      </div>
      <div class="au-switch">
        <button class="${tab.data ? '' : 'au-active'}" data-au="steps">步骤编排</button>
        <button class="${tab.data ? 'au-active' : ''}" data-au="data">测试数据</button>
      </div>
      ${tab.data ? dataPanel(ctx, tab, locked) : stepsPanel(ctx, tab, locked)}
      <div class="au-limits">${icon('info', 14)}
        ${ctx.origins?.length ? '仅可运行允许的公网接口 · 每次最多 100 步 · 场景限时 90 秒' : '尚未配置允许测试的公网来源，请联系管理员。'}
      </div>` : dataPanel(ctx, tab, locked)}`
}

export function renderAutomation(ctx) {
  const state = ctx.automation
  state.tabs ??= []
  state.reports ??= []
  state.query ??= ''
  const tab = active(state)
  return `<aside class="side au-side">
    <div class="row au-heading"><strong>自动化测试</strong><span class="spacer"></span>
      ${ctx.readonly ? '' : tool('menu', '新建测试', state.menu ? 'close' : 'plus', ` aria-expanded="${!!state.menu}"`)}
    </div>
    ${state.menu && !ctx.readonly ? `<div class="au-menu card">${newButtons(ctx)}</div>` : ''}
    <div class="row au-find">
      <div class="au-search">${icon('search')}<input type="search" placeholder="搜索场景、数据或报告" aria-label="搜索场景、数据或报告" value="${esc(state.query)}" data-field="query"></div>
      <label class="icon-btn${state.filter ? ' active' : ''}" title="筛选类型">${icon('filter')}
        <select data-field="filter" aria-label="筛选类型"><option value="">全部类型</option>
          ${Object.entries(type).map(([kind, config]) => `<option value="${kind}"${kind === state.filter ? ' selected' : ''}>${config.name}</option>`).join('')}
        </select>
      </label>
    </div>
    <div class="au-tree">${tree(ctx)}</div>
  </aside>
  <section class="main-pane au-work">
    ${tabBar(ctx)}
    ${tab ? `<section class="au-body">${tab.kind === 'report' ? renderReport(ctx, tab) : renderEditor(ctx, tab)}</section>`
      : `<section class="au-start">${ctx.readonly ? '<div class="muted">从左侧选择场景用例或测试数据</div>' : newButtons(ctx)}</section>`}
  </section>`
}

function select(state, kind, id, draft, fresh = false) {
  state.kind = kind
  state.id = id
  if (!active(state)) {
    state.tabs.push({ kind, id, draft: structuredClone(draft), fresh, dirty: fresh,
      text: jsonText(kind === 'data' ? draft.rows : draft.data) })
  }
}

function closeTab(state, tab) {
  state.tabs.splice(state.tabs.indexOf(tab), 1)
  if (!active(state)) {
    state.kind = state.tabs.at(-1)?.kind
    state.id = state.tabs.at(-1)?.id
  }
}

// Only submit through the project's compare-and-swap save. Preserve drafts on errors.
function snapshot(tab, project) {
  const item = structuredClone(tab.draft)
  item.name = item.name.trim()
  if (!item.name) throw Error('请填写名称')
  const rows = parseDataset(tab.text)
  if (tab.kind === 'data') {
    if (!rows.length) throw Error('静态数据至少需要一行')
    item.rows = rows
  } else {
    if (item.dataset_id && !byId(project, 'data', item.dataset_id)) throw Error('请选择存在的静态数据集')
    item.data = rows
    item.folder = item.folder.trim()
  }
  return item
}

async function save(ctx, tab, item, remove = false) {
  const project = structuredClone(ctx.project)
  const list = project[type[tab.kind].list] ??= []
  const index = list.findIndex(entry => entry.id === item.id)
  if (!tab.fresh && index < 0) throw Error('此项已被删除，请关闭标签或创建副本')
  if (remove) {
    if (tab.kind === 'data' && (project.scenarios.some(s => s.dataset_id === item.id) ||
      ctx.automation.tabs.some(t => t.kind === 'scene' && t.draft.dataset_id === item.id))) {
      throw Error('仍有场景使用此数据集，请先解除关联')
    }
    list.splice(index, 1)
  } else if (index < 0) list.push(item)
  else list[index] = item
  await ctx.save(project)
  if (!remove) {
    const saved = byId(ctx.project, tab.kind, item.id)
    if (!saved) throw Error('保存后未找到此项，请检查引用的接口')
    tab.draft = structuredClone(saved)
    tab.fresh = tab.dirty = false
    tab.text = jsonText(tab.kind === 'data' ? tab.draft.rows : tab.draft.data)
  }
}

function downloadReport(report) {
  const link = document.createElement('a')
  link.href = URL.createObjectURL(new Blob([JSON.stringify(report, null, 2)], { type: 'application/json' }))
  link.download = 'report-' + Number(report.created) + '.json'
  link.click()
  setTimeout(() => URL.revokeObjectURL(link.href), 1000)
}

async function submit(ctx, state, tab, action) {
  const id = ctx.meta.id
  const page = ctx.page
  const item = action === 'delete' ? tab.draft : snapshot(tab, ctx.project)
  if (action === 'run') {
    if (!ctx.canRun || !ctx.origins?.length) throw Error('当前项目未启用线上测试')
    validateRun(ctx.project, item)
    if (item.dataset_id && edited(state, 'data', item.dataset_id)) throw Error('请先保存所引用的静态数据')
    if (ctx.tabs?.some(t => t.kind === 'request' && t.dirty && item.steps.includes(t.id))) {
      throw Error('请先保存步骤中引用的接口，或关闭对应的草稿')
    }
  }
  if (action === 'delete' && !confirm('确认从项目中删除“' + item.name + '”？')) return
  tab.busy = action
  ctx.redraw()
  try {
    if (tab.dirty || action === 'delete') await save(ctx, tab, item, action === 'delete')
    if (ctx.isCurrent?.() === false || ctx.automation !== state || ctx.meta?.id !== id) return
    if (action === 'delete') {
      closeTab(state, tab)
      ctx.toast('已删除', 'success')
    } else if (action === 'run') {
      const report = await runScenario(ctx, tab.draft)
      if (ctx.isCurrent?.() === false || ctx.automation !== state || ctx.meta?.id !== id) return
      state.reports.unshift(report)
      if (state.reports.length > 20) {
        const old = state.reports.pop()
        const expired = state.tabs.find(t => t.kind === 'report' && t.id === old.id)
        if (expired) closeTab(state, expired)
      }
      if (active(state) === tab) select(state, 'report', report.id, report)
      ctx.toast(report.passed ? '测试全部通过' : '测试未通过，请查看运行报告', report.passed ? 'success' : 'error')
    } else ctx.toast('已保存', 'success')
  } finally {
    tab.busy = null
    if (ctx.automation === state && ctx.meta?.id === id && ctx.page === page) ctx.redraw()
  }
}

export function mountAutomation(root, ctx) {
  const state = ctx.automation
  const render = (keepPosition = false) => {
    const treeOffset = root.querySelector('.au-tree')?.scrollTop || 0
    const scroll = keepPosition ? root.querySelector('.au-body')?.scrollTop : 0
    root.innerHTML = renderAutomation(ctx)
    root.querySelector('.au-tree').scrollTop = treeOffset
    if (scroll) root.querySelector('.au-body').scrollTop = scroll
  }
  // Dragging the step index is a shortcut. The up/down buttons work without a pointer.
  let drag, target
  root.ondragstart = event => {
    const row = event.target.closest('.au-index[draggable]')?.closest('[data-step]')
    const tab = active(state)
    if (!row || ctx.readonly || tab?.busy) return
    drag = { tab, from: Number(row.dataset.step) }
    event.dataTransfer.effectAllowed = 'move'
    event.dataTransfer.setData('text/plain', row.dataset.step)
  }
  root.ondragover = event => {
    if (!drag || drag.tab !== active(state)) return
    const row = event.target.closest('[data-step]')
    if (target !== row) target?.removeAttribute('data-drop')
    target = row
    if (!row) return
    event.preventDefault()
    const to = Number(row.dataset.step)
    if (to !== drag.from) row.dataset.drop = to > drag.from ? 'after' : 'before'
  }
  root.ondragend = () => {
    target?.removeAttribute('data-drop')
    drag = target = null
  }
  root.ondrop = event => {
    const row = event.target.closest('[data-step]')
    if (!drag) return
    event.preventDefault()
    if (!row || ctx.readonly || drag.tab !== active(state) || drag.tab.busy) return
    moveStep(drag.tab, drag.from, Number(row.dataset.step))
    root.ondragend()
    render(true)
  }
  let pendingPreview
  function mark(tab) {
    tab.dirty = true
    root.querySelector('.au-active .au-dot').hidden = false
    root.querySelector('[data-au="save"]').disabled = false
    const run = root.querySelector('[data-au="run"]')
    if (run) run.innerHTML = icon('play') + '保存并运行'
  }
  root.oninput = event => {
    const { value, dataset: { field } } = event.target
    const tab = active(state)
    if (field === 'query') {
      state.query = value
      root.querySelector('.au-tree').innerHTML = tree(ctx)
    } else if (field === 'pick') root.querySelector('.au-options').innerHTML = picker(ctx.project, value)
    else if (tab && !ctx.readonly && !tab.busy && ['name', 'text', 'folder'].includes(field)) {
      mark(tab)
      if (field === 'text') {
        tab.text = value
        const target = root.querySelector('.au-preview')
        clearTimeout(pendingPreview)
        if (value.length < 16384) target.innerHTML = preview(value, tab.kind === 'data')
        else {
          target.textContent = '解析数据中…'
          pendingPreview = setTimeout(() => {
            if (target.isConnected) target.innerHTML = preview(value, tab.kind === 'data')
          }, 200)
        }
      } else {
        tab.draft[field] = value
        if (field === 'name') root.querySelector('.au-tab.au-active [data-tab-name]').textContent = value || type[tab.kind].name
      }
    }
  }
  root.onchange = event => {
    const tab = active(state)
    const { value, checked, dataset: { field } } = event.target
    if (field === 'filter') { state.filter = value; render(); return }
    if (field === 'failed') { tab.failed = checked; render(); return }
    if (!tab || ctx.readonly || tab.busy || !['source', 'stop'].includes(field)) return
    if (field === 'source') tab.draft.dataset_id = value
    if (field === 'stop') tab.draft.stop_on_fail = checked
    mark(tab)
    render()
  }
  root.onclick = async event => {
    const button = event.target.closest('button[data-au]')
    if (!button || button.disabled) return
    const { au: act, kind, id, index } = button.dataset
    const tab = active(state)
    try {
      state.menu = (act === 'menu' || (act === 'home' && !tab)) && !state.menu
      if (act === 'menu') return render()
      if (act === 'open') select(state, kind, id, allOf(ctx, kind).find(entry => entry.id === id))
      else if (act === 'home') state.kind = state.id = null
      else if (act === 'close') {
        const target = state.tabs.find(item => item.kind === kind && item.id === id)
        if (target.busy || (target.dirty && !confirm('关闭后将丢弃本标签未保存的修改，确定关闭？'))) return
        closeTab(state, target)
      } else if (act === 'download') return downloadReport(tab.draft)
      else if (act === 'source') select(state, 'data', tab.draft.dataset_id, byId(ctx.project, 'data', tab.draft.dataset_id))
      else if (act === 'request') return ctx.open('request', id)
      else if (act === 'steps' || act === 'data') tab.data = act === 'data'
      else if (ctx.readonly) return
      else if (act === 'new-request') return ctx.newRequest()
      else if (act === 'new-scene' || act === 'new-data') {
        const key = uid()
        if (act === 'new-data') select(state, 'data', key, { id: key, name: '未命名数据集', rows: [] }, true)
        else select(state, 'scene', key, { id: key, name: '未命名场景', folder: '', steps: [], data: [], dataset_id: '', stop_on_fail: false }, true)
      } else if (!tab || tab.busy) return
      else if (act === 'duplicate') {
        const item = snapshot(tab, ctx.project)
        item.id = uid()
        item.name += ' 副本'
        select(state, tab.kind, item.id, item, true)
      } else if (act === 'pick') tab.picker = !tab.picker
      else if (['save', 'run', 'delete'].includes(act)) {
        await submit(ctx, state, tab, act)
        return
      } else {
        const steps = tab.draft.steps
        const i = Number(index)
        if (act === 'format') tab.text = jsonText(parseDataset(tab.text))
        else if (act === 'add') steps.push(id)
        else if (act === 'remove') steps.splice(i, 1)
        else if (act === 'up' || act === 'down') {
          moveStep(tab, i, i + (act === 'up' ? -1 : 1))
        }
        tab.dirty = true
      }
      render(['up', 'down', 'remove', 'add'].includes(act))
      root.querySelector('.au-tab.au-active')?.scrollIntoView({ inline: 'nearest', block: 'nearest' })
      if (act === 'new-data' || act === 'new-scene') root.querySelector('[data-field="name"]').select()
      if (act === 'pick') root.querySelector('[data-field="pick"]')?.focus()
    } catch (err) { ctx.toast(err.message, 'error') }
  }
}
