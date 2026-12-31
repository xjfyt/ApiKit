// Browser automation uses the same string-valued data and request IDs as the Rust runner.
// Keep unfinished text per tab. Only validated snapshots can be saved or executed.
import { esc, icon, uid } from './ui.js'
import { editCondition, hasMaskedValue, stepSettings, stepSummary, validateOptions } from './automation-rules.js'
import { canBeElse, editLoop, loopCaption, moveIssue } from './automation-flow.js'
import { renderGraph } from './automation-graph.js'
import { renderTrend } from './automation-trend.js'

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

const defaultStep = () => ({ disabled: false, variable: '', op: '', expected: '', repeat: 1, delay_ms: 0 })

// Options belong to a position, not a request ID. One request can be used in
// multiple positions with different conditions. Old scenes have no options.
function alignedOptions(scene) {
  const options = scene.options ??= []
  while (options.length < scene.steps.length) options.push(defaultStep())
  return options
}

function requestIndex(project) {
  return new Map(project.requests.map(request => [request.id, request]))
}

export function validateRun(project, scene) {
  return executionPlan(project, [scene])
}

function countRequests(project, scene, requests, inlineRows = scene.data?.length) {
  if (!scene.steps.length) throw Error('请先添加测试步骤')
  const ranges = validateOptions(scene)
  let iterations = 0, wait = 0, positions = 0
  scene.steps.forEach((id, index) => {
    const request = requests.get(id)
    if (!request) throw Error('有步骤引用了已删除的接口，请重新添加')
    const option = scene.options?.[index]
    const cycles = ranges[index]?.count ?? 1
    positions += cycles
    if (option?.disabled) return
    if (hasMaskedValue(option)) {
      throw Error(`第 ${index + 1} 步的比较值已脱敏，请重新填写`)
    }
    if (request.wait_ms > 5000) throw Error(`第 ${index + 1} 步的接口前置等待超过 5 秒`)
    const repeat = (option?.repeat || 1) * cycles
    iterations += repeat
    wait += repeat * ((option?.delay_ms || 0) + (request.wait_ms || 0))
  })
  if (!iterations) throw Error('请至少启用一个测试步骤')
  let count = inlineRows || 1
  if (scene.dataset_id) {
    const datasets = (project.datasets || []).filter(data => data.id === scene.dataset_id)
    if (datasets.length !== 1) throw Error('找不到唯一的静态数据集，请重新选择')
    count = datasets[0].rows.length
    if (!count) throw Error('静态数据集为空，请先添加数据')
  }
  const steps = count * iterations
  if (count * positions > 100) throw Error('数据行数乘以展开后的步骤数（含循环和停用）不能超过 100')
  if (steps > 100) throw Error(`预计最多 ${steps} 步，网页端每次最多执行 100 步`)
  if (wait * count >= 90000) throw Error('计划等待时间已达到场景的 90 秒上限，请缩短等待或减少重复次数')
  return { calls: steps, positions: count * positions }
}

function suiteScenes(project, suite) {
  if (!suite.scene_ids.length) throw Error('请先添加测试场景')
  if (suite.scene_ids.length > 100) throw Error('测试套件最多包含 100 个场景')
  if (new Set(suite.scene_ids).size !== suite.scene_ids.length) throw Error('同一套件不能重复添加相同场景')
  const scenes = new Map(project.scenarios.map(scene => [scene.id, scene]))
  return suite.scene_ids.map(id => {
    if (!scenes.has(id)) throw Error('套件引用的场景已删除，请重新添加')
    return scenes.get(id)
  })
}

const stepIds = tab => tab.kind === 'suite' ? tab.draft.scene_ids : tab.draft.steps

function moveStep(tab, from, to) {
  const steps = stepIds(tab)
  if (!Number.isInteger(from) || !Number.isInteger(to) || from === to ||
      from < 0 || from >= steps.length || to < 0 || to >= steps.length) return
  const move = list => list.splice(to, 0, list.splice(from, 1)[0])
  if (tab.draft.options?.length) move(alignedOptions(tab.draft))
  move(steps)
  if (tab.settings === from) tab.settings = to
  else if (from < tab.settings && tab.settings <= to) tab.settings--
  else if (from > tab.settings && tab.settings >= to) tab.settings++
  tab.dirty = true
  return true
}

const canRun = ctx => ctx.canRun && (!ctx.readonly || ctx.meta.role === 'runner')

export async function runScenario(ctx, scene) {
  if (!canRun(ctx)) throw Error('当前角色无测试执行权限')
  if (!ctx.origins?.length) throw Error('请先在服务端配置允许测试的公网来源')
  if (ctx.readonly && JSON.stringify(byId(ctx.project, 'scene', scene.id)) !== JSON.stringify(scene)) {
    throw Error('仅可执行已保存的场景')
  }
  validateRun(ctx.project, scene)
  return ctx.api(`/api/projects/${encodeURIComponent(ctx.meta.id)}/execute`, {
    method: 'POST', body: { scenario_id: scene.id, version: ctx.meta.version },
  })
}

const type = {
  scene: { list: 'scenarios', name: '场景用例', icon: 'test', create: '新建场景用例' },
  suite: { list: 'suites', name: '测试套件', icon: 'layers', create: '新建测试套件' },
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
      const meta = kind === 'report' ? shortTime(item) : kind === 'scene' ? item.steps.length + ' 步'
        : kind === 'suite' ? item.scene_ids.length + ' 个场景' : item.rows.length + ' 行'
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
  return ['scene', 'data', 'suite'].map(kind =>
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

function picker(project, tab, query = '') {
  const suite = tab.kind === 'suite'
  const found = (suite ? project.scenarios : project.requests).filter(r =>
    fuzzy([r.method, r.name, r.url, r.folder].join(' '), query))
  if (!found.length) return `<div class="au-hint">没有匹配的已保存${suite ? '场景' : '接口'}</div>`
  return found.slice(0, 120).map(item => {
    const added = suite && tab.draft.scene_ids.includes(item.id)
    return `<button class="au-option row" data-au="add" data-id="${esc(item.id)}"${disabled(added)}>
      ${suite ? glyph('scene') : method(item)}<span class="truncate">${esc(item.name || item.url)}</span>
      <small class="truncate">${suite ? esc(item.folder || '未分组') + ' · ' + item.steps.length + ' 步' : esc(item.url)}</small>
      ${icon(added ? 'check' : 'plus', 14)}
    </button>`
  }).join('') + (found.length > 120 ? '<div class="au-hint">仅显示前 120 项，可继续搜索缩小范围</div>' : '')
}

function method(r) {
  return `<b class="au-method" data-method="${esc(r.method)}">${esc(r.method)}</b>`
}

function tableKeys(rows) {
  const keys = new Set()
  for (const row of rows) {
    for (const key of Object.keys(row)) {
      keys.add(key)
      if (keys.size === 100) return keys
    }
  }
  return keys
}

// Retain only the shape of the unfinished table between editor keystrokes.
// snapshot() always reparses and validates the values before a save or run.
function inlineInfo(tab) {
  if (!tab.tableInfo) {
    const rows = parseDataset(tab.text)
    tab.tableInfo = { length: rows.length, keys: tableKeys(rows) }
  }
  return tab.tableInfo
}

function variableChoices(project, tab, requests, index) {
  const names = new Set()
  const scene = tab.draft
  for (let n = index - 1; n >= 0 && names.size < 100; n--) {
    if (scene.options?.[n]?.disabled) continue
    for (const rule of requests.get(scene.steps[n])?.rules || []) {
      const key = rule.capture || (rule.op === 'capture' && rule.expected)
      if (key) names.add(key.trim())
    }
  }
  if (scene.dataset_id) {
    const rows = byId(project, 'data', scene.dataset_id)?.rows || []
    for (const name of tableKeys(rows)) names.add(name)
  } else {
    try {
      for (const name of inlineInfo(tab).keys) names.add(name)
    } catch { /* Invalid table text remains editable. The estimate displays its error. */ }
  }
  return [...names].filter(name => name && !/[{}\p{Cc}]/u.test(name)).slice(0, 100)
    .map(name => `<option value="${esc(name)}"></option>`).join('')
}

function executionPlan(project, scenes, inlineRows, requests = requestIndex(project)) {
  let calls = 0, positions = 0
  for (const scene of scenes) {
    const cost = countRequests(project, scene, requests, inlineRows)
    calls += cost.calls
    positions += cost.positions
    if (calls > 100) throw Error('套件的执行次数超过网页端的 100 步上限')
    if (positions > 100) throw Error('套件展开后的步骤数（含循环和停用）超过网页端的 100 步上限')
  }
  return calls
}

function estimate(project, tab, requests) {
  if (!stepIds(tab).length) return ''
  try {
    const suite = tab.kind === 'suite'
    const scenes = suite ? suiteScenes(project, tab.draft) : [tab.draft]
    let rows
    if (!suite && !tab.draft.dataset_id) rows = inlineInfo(tab).length
    return `<span title="按全部数据行、两个分支、循环轮数和单步执行次数估算">最多发送 ${executionPlan(project, scenes, rows, requests)} 次请求</span>`
  } catch (error) {
    return `<span class="au-bad">${esc(error.message)}</span>`
  }
}

function stepsPanel(ctx, tab, locked) {
  const suite = tab.kind === 'suite'
  const resource = suite ? '场景' : '接口'
  const resources = suite ? ctx.project.scenarios : ctx.project.requests
  const items = new Map(resources.map(r => [r.id, r]))
  const steps = stepIds(tab)
  let loopEnd = 0, caption = ''
  return `<div class="au-tools row">
    <strong>${suite ? '场景顺序' : '测试步骤'}</strong><span class="muted">${steps.length}</span>
    ${suite && tab.busy === 'run'
      ? `<span role="status" class="au-running">${esc(tab.progress || '准备运行…')}</span>`
      : `<span role="status" class="au-estimate">${estimate(ctx.project, tab, suite ? undefined : items)}</span>`}
    <span class="spacer"></span>
    ${locked ? '' : `<button class="btn small" data-au="pick">${icon(tab.picker ? 'close' : 'plus', 14)}${tab.picker ? '收起' : '添加'}${resource}</button>`}
  </div>
  ${tab.picker && !locked ? `<section class="card au-picker">
    <div class="au-search">${icon('search')}<input data-field="pick" placeholder="${suite ? '按场景名称或目录搜索' : '按名称、地址或方法搜索'}" aria-label="搜索已保存${resource}"></div>
    <div class="au-options">${picker(ctx.project, tab)}</div>
  </section>` : ''}
  <div class="au-steps">${steps.map((id, i) => {
    const item = items.get(id)
    const option = tab.draft.options?.[i] || {}
    const previous = tab.draft.options?.[i - 1]
    const off = option.disabled || (option.op === 'else' && previous?.disabled)
    if (!suite && Number.isInteger(option.loop_steps) && option.loop_steps > 0) {
      loopEnd = i + option.loop_steps
      caption = loopCaption(tab.draft, i)
    }
    const open = !suite && tab.settings === i
    const attrs = ` data-index="${i}"`
    return `<section class="au-step card${open ? ' au-editing' : ''}${off ? ' au-off' : ''}" data-step="${i}">
      <div class="au-step-row row">
        <strong class="au-index"${locked ? '' : ' draggable="true" tabindex="0" aria-keyshortcuts="Alt+ArrowUp Alt+ArrowDown" title="拖动排序，或按 Alt + ↑ / ↓"'}>${i + 1}</strong>
        ${suite ? glyph('scene') : `<input type="checkbox" aria-label="启用第 ${i + 1} 步" title="启用步骤" data-field="enabled"${attrs}${option.disabled ? '' : ' checked'}${disabled(locked)}>`}
        ${!item ? `<span class="au-bad">${resource}已删除</span><span class="spacer"></span>`
          : suite ? `<button class="au-link truncate" data-au="open" ${ref('scene', id)} title="查看场景">${esc(item.name)}</button>
            <span class="muted truncate">${esc(item.folder || '未分组')}</span><span class="spacer"></span>
            <small>${item.steps.length} 步</small>`
          : `${method(item)}<button class="au-link truncate" data-au="request" data-id="${esc(id)}" title="查看接口和断言">${esc(item.name || item.url)}</button>
            <small class="au-url truncate" title="${esc(item.url)}">${esc(item.url)}</small>
            <small class="au-rules">${item.rules?.length ? item.rules.length + ' 条规则' : '默认 2xx'}</small>`}
        ${i < loopEnd ? caption : ''}
        ${suite ? '' : `<button class="au-tune${option.op ? option.op === 'else' ? ' au-else' : ' au-if' : ''}" data-au="settings"${attrs} aria-expanded="${open}" title="设置条件分支、循环区段、次数和等待时间">
          ${icon('sliders', 14)}<span>${esc(stepSummary(option, previous))}</span></button>`}
        ${locked ? '' : `<div class="row au-step-actions">
          ${tool('up', '上移', 'arrow-up', attrs + disabled(i === 0))}
          ${tool('down', '下移', 'arrow-down', attrs + disabled(i + 1 === steps.length))}
          ${tool('remove', suite ? '移除场景' : '移除步骤', 'close', attrs)}
        </div>`}
      </div>
      ${open ? stepSettings(option, i, locked, option.op && option.op !== 'else' ? variableChoices(ctx.project, tab, items, i) : '', tab.draft) : ''}
    </section>`
  }).join('') || `<div class="au-empty-steps">
    ${icon(suite ? 'layers' : 'list', 28)}<strong>${suite ? '尚未添加场景' : '暂无测试步骤'}</strong>
    ${!resources.length && !locked
      ? `<button class="btn" data-au="${suite ? 'new-scene' : 'new-request'}">${suite ? '新建场景用例' : '新建 HTTP 接口'}</button>`
      : `<span>按顺序添加已保存的${resource}，点击名称可查看${suite ? '步骤' : '断言'}。</span>`}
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

const measured = value => Number.isSafeInteger(value) && value > 0
const duration = us => us < 1000 ? us + ' μs' : us / 1000 + ' ms'

// Aggregate before formatting. Older servers truncated each request to whole
// milliseconds, so zero on a completed HTTP response means an upper bound.
function requestTime(steps) {
  let us = 0, truncated = 0, subMs = 0
  for (const step of steps) {
    if (step.state === 'skip') continue
    if (measured(step.elapsed_us)) us += step.elapsed_us
    else if (measured(step.elapsed_ms)) {
      us += step.elapsed_ms * 1000
      truncated++
    } else if (step.elapsed_ms === 0 && (step.status || step.state === 'pass')) subMs++
  }
  if (!us) return subMs ? '< ' + subMs + ' ms' : '—'
  if (subMs) return '< ' + duration(us + (truncated + subMs) * 1000)
  return duration(us)
}

function renderReport(ctx, tab) {
  const report = tab.draft
  const scene = report.scene_id && byId(ctx.project, 'scene', report.scene_id)
  const suite = report.suite_id && byId(ctx.project, 'suite', report.suite_id)
  const stepKey = s => [s.scene_id, s.row, s.step, s.cycle || 0].join('/')
  const repeated = new Set(report.steps.filter(s => s.iteration > 0).map(stepKey))
  const count = report.steps.length
  const pass = report.steps.filter(s => s.state === 'pass').length
  const skip = report.steps.filter(s => ['skip', 'cancelled'].includes(s.state)).length
  const labels = { pass: '通过', skip: '跳过', error: '错误', fail: '失败', cancelled: '已取消' }
  return `<div class="row au-tools">
      <strong class="${report.passed ? 'au-ok' : 'au-bad'}">${report.passed ? skip ? '通过' : '全部通过' : '未通过'}</strong>
      <span class="truncate">${esc(report.name)}</span><span class="spacer"></span>
      ${scene ? `<button class="btn" data-au="open" ${ref('scene', scene.id)}>${icon('test')}查看场景</button>` : ''}
      ${suite ? `<button class="btn" data-au="open" ${ref('suite', suite.id)}>${icon('layers')}查看套件</button>` : ''}
      <button class="btn" data-au="download">${icon('download')}导出报告</button>
    </div>
    <div class="card au-stats">
      <div class="row">
        <span class="au-ok">通过 ${pass}</span>
        <span class="au-bad">失败 ${count - pass - skip}</span>
        <span>跳过 ${skip}</span><span class="spacer"></span>
        ${report.parallel > 1 && measured(report.wall_us) ? `<span>并发上限 ${esc(report.parallel)} · 网页计时 ${duration(report.wall_us)}</span>` : ''}
        <span>请求合计 ${esc(requestTime(report.steps))}</span>
        ${measured(report.duration_us) ? `<span>${report.scenes ? '场景合计' : '总耗时'}（含等待） ${duration(report.duration_us)}</span>` : ''}
      </div>
      <div class="au-progress"><i style="width:${pass * 100 / (count || 1)}%"></i><i style="width:${(count - pass - skip) * 100 / (count || 1)}%"></i></div>
      <small>${esc(shortTime(report))} · 本次会话保留最近 20 份报告</small>
      ${report.scenes ? `<div class="au-summary">${report.scenes.map(entry =>
        `<span class="${entry.state === 'pass' ? 'au-ok' : entry.state === 'fail' ? 'au-bad' : 'muted'}">${esc(entry.name)} · ${labels[entry.state]}${measured(entry.duration_us) ? ' · ' + duration(entry.duration_us) : ''}</span>`).join('')}</div>` : ''}
      ${report.reason ? `<p role="status">${esc(report.reason)}</p>` : ''}
    </div>
    ${renderTrend(ctx, report)}
    <div class="au-tools row"><strong>执行明细</strong><span class="spacer"></span>
      <label class="row"><input type="checkbox" data-field="failed" ${tab.failed ? 'checked' : ''}>仅看失败</label>
    </div>
    ${report.steps.filter(s => !tab.failed || ['fail', 'error'].includes(s.state)).map(s => {
      const fail = ['fail', 'error'].includes(s.state)
      return `<details class="card au-result"${fail ? ' open' : ''}>
        <summary>${s.scene_name ? `<small class="au-scene-name truncate">${esc(s.scene_name)}</small>` : ''}
          <small>第 ${Number(s.row) + 1} 行 · 步骤 ${Number(s.step) + 1}${s.cycle > 0 ? ' · 第 ' + Number(s.cycle) + ' 轮' : ''}${repeated.has(stepKey(s)) ? ' · 第 ' + (Number(s.iteration || 0) + 1) + ' 次' : ''}</small>
          <strong class="truncate">${esc(s.name)}</strong><span class="spacer"></span>
          <small>${s.status ? 'HTTP ' + esc(s.status) + ' · ' : ''}${esc(requestTime([s]))}</small>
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

// This is a one-run choice. Keep the saved suite portable and default to serial
// execution even for someone reopening their own suite.
const widths = [1, 2, 3, 4]
const parallelism = tab => widths.includes(tab.parallel) ? tab.parallel : 1

function suiteOptions(ctx, tab) {
  const width = parallelism(tab)
  return `<div class="row au-parallel">
    ${canRun(ctx) ? `<label class="row">${icon('branch', 15)} 本次执行
      <select data-field="parallel"${disabled(tab.busy)}>${widths.map(n =>
        `<option value="${n}"${width === n ? ' selected' : ''}>${n === 1 ? '串行' : n + ' 个场景并发'}</option>`).join('')}</select>
    </label>` : ''}
    <span class="muted">${width === 1 ? '按顺序运行已保存的场景，各自使用独立的测试数据。' :
      '仅适合互不依赖的场景。停止后不再启动新场景，已启动的场景会继续运行。'}请保持页面打开。</span>
  </div>`
}

function renderEditor(ctx, tab) {
  const locked = ctx.readonly || tab.busy
  const d = tab.draft
  const scene = tab.kind === 'scene'
  const suite = tab.kind === 'suite'
  const runnable = scene || suite
  const available = canRun(ctx) && ctx.origins?.length && !(ctx.readonly && (tab.fresh || tab.dirty))
  const running = tab.busy === 'run'
  return `<div class="au-title row">
      ${glyph(tab.kind, 22)}
      <input data-field="name" aria-label="名称" placeholder="填写${type[tab.kind].name}名称" value="${esc(d.name)}"${disabled(locked)}>
      <span class="spacer"></span>
      ${ctx.readonly ? `<small>${runnable && canRun(ctx) ? '仅执行已保存内容' : '只读'}</small>` : `
        ${tool('duplicate', '创建副本', 'copy', disabled(locked))}
        ${tab.fresh ? '' : tool('delete', '删除', 'trash', disabled(locked))}
        <button class="btn${runnable ? '' : ' primary'}" data-au="save"${disabled(locked || !tab.dirty)}>${icon('save')}保存</button>`}
      ${suite && running ? `<button class="btn danger" data-au="stop-suite"${disabled(tab.stop)}>
        ${icon('stop')}${tab.stop ? '等待已启动场景结束' : parallelism(tab) > 1 ? '停止派发' : '本场景后停止'}</button>`
        : runnable && canRun(ctx) ? `<button class="btn primary" data-au="run"${disabled(tab.busy || !available)}>
          ${icon('play')}${running ? '运行中…' : tab.dirty ? '保存并运行' : '运行'}
        </button>` : ''}
    </div>
    ${runnable ? `
      <div class="row au-meta">
        ${scene ? `<label class="row">${icon('folder')}<input aria-label="场景目录" data-field="folder" value="${esc(d.folder)}" placeholder="未分组"${disabled(locked)}></label>` : ''}
        <button class="truncate" data-act="origins" title="查看线上调试范围">${icon('globe', 14)} ${ctx.origins?.length || 0} 个允许的公网来源</button>
        <span class="spacer"></span>
        <label class="row" title="${suite ? '场景失败后不再启动后续场景' : '某行失败后跳过后续所有数据行'}"><input type="checkbox" data-field="stop" ${d.stop_on_fail ? 'checked' : ''}${disabled(locked)}>失败后停止${suite ? '套件' : '场景'}</label>
      </div>
      ${scene ? `<div class="au-switch">
        <button class="${tab.data || tab.graph ? '' : 'au-active'}" data-au="steps">步骤编排</button>
        <button class="${tab.graph ? 'au-active' : ''}" data-au="graph">流程图</button>
        <button class="${tab.data ? 'au-active' : ''}" data-au="data">测试数据</button>
      </div>` : suiteOptions(ctx, tab)}
      ${scene && tab.data ? dataPanel(ctx, tab, locked)
        : scene && tab.graph ? renderGraph(ctx.project, d, estimate(ctx.project, tab))
        : stepsPanel(ctx, tab, locked)}
      <div class="au-limits">${icon('info', 14)}
        ${ctx.origins?.length ? '仅可运行允许的公网接口 · 每次最多 100 步 · 单场景限时 90 秒' : '尚未配置允许测试的公网来源，请联系管理员。'}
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
      <div class="au-search">${icon('search')}<input type="search" placeholder="搜索场景、套件或数据" aria-label="搜索场景、套件、数据或报告" value="${esc(state.query)}" data-field="query"></div>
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
      : `<section class="au-start">${ctx.readonly ? '<div class="muted">从左侧选择场景用例、测试套件或数据</div>' : newButtons(ctx)}</section>`}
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

export function openAutomation(ctx, kind, id) {
  if (!['scene', 'data', 'suite'].includes(kind)) return false
  const item = byId(ctx.project, kind, id)
  if (!item) return false
  const state = ctx.automation ??= {}
  state.tabs ??= []
  state.menu = false
  select(state, kind, id, item)
  return true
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
  if (tab.kind === 'suite') {
    if (project.suites?.some(s => s.id !== item.id && s.name.trim() === item.name)) {
      throw Error('测试套件名称已存在，请更换名称')
    }
    if (item.scene_ids.length) suiteScenes(project, item)
    return item
  }
  const rows = parseDataset(tab.text)
  if (tab.kind === 'data') {
    if (!rows.length) throw Error('静态数据至少需要一行')
    item.rows = rows
  } else {
    validateOptions(item)
    if (item.dataset_id && !byId(project, 'data', item.dataset_id)) throw Error('请选择存在的静态数据集')
    item.data = rows
    item.folder = item.folder?.trim() || ''
  }
  return item
}

async function save(ctx, tab, item, remove = false) {
  const project = structuredClone(ctx.project)
  const list = project[type[tab.kind].list] ??= []
  const index = list.findIndex(entry => entry.id === item.id)
  if (!tab.fresh && index < 0) throw Error('此项已被删除，请关闭标签或创建副本')
  if (remove) {
    if (tab.kind === 'scene' && (project.suites?.some(s => s.scene_ids.includes(item.id)) ||
      ctx.automation.tabs.some(t => t.kind === 'suite' && t.draft.scene_ids.includes(item.id)))) {
      throw Error('仍有测试套件使用此场景，请先解除关联')
    }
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
    tab.tableInfo = undefined
  }
}

function downloadReport(report) {
  const link = document.createElement('a')
  link.href = URL.createObjectURL(new Blob([JSON.stringify(report, null, 2)], { type: 'application/json' }))
  link.download = 'report-' + Number(report.created) + '.json'
  link.click()
  setTimeout(() => URL.revokeObjectURL(link.href), 1000)
}

function checkDrafts(ctx, scene, suite) {
  if (suite && edited(ctx.automation, 'scene', scene.id)) throw Error('请先保存套件引用的场景「' + scene.name + '」')
  if (scene.dataset_id && edited(ctx.automation, 'data', scene.dataset_id)) throw Error('请先保存所引用的静态数据')
  if (ctx.tabs?.some(t => t.kind === 'request' && t.dirty && scene.steps.includes(t.id))) {
    throw Error('请先保存步骤中引用的接口，或关闭对应的草稿')
  }
}

function preflight(ctx, tab, item) {
  if (!canRun(ctx) || !ctx.origins?.length) throw Error('当前项目未启用线上测试')
  if (ctx.readonly && (tab.dirty || tab.fresh ||
      JSON.stringify(byId(ctx.project, tab.kind, tab.id)) !== JSON.stringify(tab.draft))) {
    throw Error('仅可执行已保存的测试')
  }
  const suite = tab.kind === 'suite'
  const scenes = suite ? suiteScenes(ctx.project, item) : [item]
  for (const scene of scenes) checkDrafts(ctx, scene, suite)
  executionPlan(ctx.project, scenes)
  return scenes
}

// Each worker claims one scene at a time. Keep the queue local to this run
// and reserve the output slot before awaiting a response. Running requests
// may have side effects, so stop dispatching without retrying or discarding them.
async function runSuite(ctx, tab, scenes, current) {
  const suite = tab.draft
  const started = performance.now()
  const report = {
    id: uid(), suite_id: suite.id, name: suite.name, version: ctx.meta.version,
    parallel: parallelism(tab), steps: [], created: Math.floor(Date.now() / 1000), passed: true,
    scenes: scenes.map(scene => ({ id: scene.id, name: scene.name, state: 'skip' })),
  }
  const results = Array(scenes.length)
  let next = 0, done = 0, halted = false
  function halt(reason) {
    halted = true
    report.passed = false
    report.reason ||= reason
  }
  function progress() {
    tab.progress = `已完成 ${done} / ${scenes.length} · 执行中 ${next - done}`
    if (active(ctx.automation) === tab && ctx.page === 'automation') {
      const live = globalThis.document?.querySelector('.au-work .au-running')
      if (live) live.textContent = tab.progress
    }
  }
  async function worker() {
    while (!halted && next < scenes.length && current()) {
      if (tab.stop) return halt('已按要求停止，后续场景未运行。')
      if (ctx.meta.version !== report.version) return halt('项目版本已变化，后续场景未运行。')
      const index = next++
      const scene = scenes[index]
      progress()
      try {
        checkDrafts(ctx, scene, true)
        const part = await runScenario(ctx, scene)
        if (!current()) return
        results[index] = part.steps.map(step => ({ ...step, scene_id: scene.id, scene_name: scene.name }))
        report.scenes[index].state = part.passed ? 'pass' : 'fail'
        if (measured(part.duration_us)) report.scenes[index].duration_us = part.duration_us
        if (!part.passed) {
          report.passed = false
          if (suite.stop_on_fail && next < scenes.length) halt('场景未通过，已停止启动后续场景。')
        }
      } catch (error) {
        if (!current()) return
        report.scenes[index].state = 'fail'
        halt(`场景「${scene.name}」执行中断，已停止套件。${error?.message || ''}`)
      }
      done++
      progress()
    }
  }
  await Promise.all(Array.from({ length: Math.min(report.parallel, scenes.length) }, worker))
  if (!current()) return
  report.steps = results.flat()
  report.wall_us = Math.max(1, Math.round((performance.now() - started) * 1000))
  // Sum server-measured scene durations only. A partial sum on interrupted
  // jobs or older servers would understate the time spent in the suite.
  const ran = report.scenes.filter(entry => entry.state !== 'skip')
  if (ran.length && ran.every(entry => measured(entry.duration_us))) {
    report.duration_us = ran.reduce((sum, entry) => sum + entry.duration_us, 0)
  }
  return report
}

async function submit(ctx, state, tab, action) {
  const id = ctx.meta.id
  const page = ctx.page
  const current = () => ctx.isCurrent?.() !== false && ctx.automation === state && ctx.meta?.id === id
  const item = action === 'delete' ? tab.draft : snapshot(tab, ctx.project)
  if (action === 'run') preflight(ctx, tab, item)
  if (action === 'delete' && !confirm('确认从项目中删除“' + item.name + '”？')) return
  tab.busy = action
  tab.stop = false
  ctx.redraw()
  try {
    if (tab.dirty || action === 'delete') await save(ctx, tab, item, action === 'delete')
    if (!current()) return
    if (action === 'delete') {
      closeTab(state, tab)
      ctx.toast('已删除', 'success')
    } else if (action === 'run') {
      const scenes = preflight(ctx, tab, tab.draft)
      const report = tab.kind === 'suite'
        ? await runSuite(ctx, tab, scenes, current)
        : await runScenario(ctx, tab.draft)
      if (!current() || !report) return
      state.reports.unshift(report)
      if (state.reports.length > 20) {
        const old = state.reports.pop()
        const expired = state.tabs.find(t => t.kind === 'report' && t.id === old.id)
        if (expired) closeTab(state, expired)
      }
      if (active(state) === tab) select(state, 'report', report.id, report)
      ctx.toast(report.passed ? '测试通过' : '测试未通过，请查看运行报告', report.passed ? 'success' : 'error')
    } else ctx.toast('已保存', 'success')
  } finally {
    if (action === 'run' && tab.kind === 'suite') tab.parallel = 1
    tab.busy = tab.progress = null
    if (current() && ctx.page === page) ctx.redraw()
  }
}

export function mountAutomation(root, ctx) {
  const state = ctx.automation
  const render = (keepPosition = false) => {
    const treeOffset = root.querySelector('.au-tree')?.scrollTop || 0
    const scroll = keepPosition ? root.querySelector('.au-body')?.scrollTop : 0
    const pickerOffset = root.querySelector('.au-options')?.scrollTop
    const query = keepPosition && root.querySelector('[data-field="pick"]')?.value
    root.innerHTML = renderAutomation(ctx)
    root.querySelector('.au-tree').scrollTop = treeOffset
    if (scroll && root.querySelector('.au-body')) root.querySelector('.au-body').scrollTop = scroll
    const search = root.querySelector('[data-field="pick"]')
    if (search && keepPosition) {
      if (query) {
        search.value = query
        root.querySelector('.au-options').innerHTML = picker(ctx.project, active(state), query)
      }
      if (pickerOffset) root.querySelector('.au-options').scrollTop = pickerOffset
    }
  }
  // Compute insertion at the pointer, then compensate for removing the source.
  let drag, target
  const movable = tab => tab && ['suite', 'scene'].includes(tab.kind) && !ctx.readonly && !tab.busy
  const handleRow = event => event.target.closest('.au-index[draggable]')?.closest('[data-step]')
  function reorder(tab, from, to, focus = false) {
    if (!movable(tab) || from === to || to < 0 || to >= stepIds(tab).length) return
    const issue = tab.kind === 'scene' && moveIssue(tab.draft, from, to)
    if (issue) return ctx.toast(issue, 'error')
    if (!moveStep(tab, from, to)) return
    render(true)
    const row = root.querySelector(`[data-step="${to}"]`)
    row?.classList?.add('au-arrived')
    if (focus) row?.querySelector?.('.au-index')?.focus()
  }
  root.onkeydown = event => {
    if (!event.altKey || !['ArrowUp', 'ArrowDown'].includes(event.key)) return
    const row = handleRow(event)
    if (!row) return
    event.preventDefault()
    const from = Number(row.dataset.step)
    reorder(active(state), from, from + (event.key === 'ArrowUp' ? -1 : 1), true)
  }
  root.ondragstart = event => {
    const source = handleRow(event)
    const tab = active(state)
    if (!source || !movable(tab)) return
    drag = { tab, source, from: Number(source.dataset.step) }
    source.dataset.dragging = 'true'
    event.dataTransfer.effectAllowed = 'move'
    event.dataTransfer.setData('text/plain', source.dataset.step)
  }
  function insertion(event) {
    const row = event.target.closest('[data-step]')
    if (target !== row) target?.removeAttribute('data-drop')
    target = row
    if (!row || !drag || drag.source.isConnected === false ||
      drag.tab !== active(state) || !movable(drag.tab)) return
    event.preventDefault()
    const to = Number(row.dataset.step)
    const box = row.getBoundingClientRect?.()
    const before = box && box.height ? event.clientY < box.top + box.height / 2 : to <= drag.from
    const gap = before ? to : to + 1
    const at = gap > drag.from ? gap - 1 : gap
    if (at === drag.from) row.removeAttribute('data-drop')
    else row.dataset.drop = before ? 'before' : 'after'
    return at
  }
  root.ondragover = event => { if (drag) insertion(event) }
  root.ondragend = () => {
    target?.removeAttribute('data-drop')
    drag?.source.removeAttribute('data-dragging')
    drag = target = null
  }
  root.ondrop = event => {
    if (!drag) return
    event.preventDefault()
    const { tab, from } = drag
    const to = insertion(event)
    root.ondragend()
    if (to !== undefined) reorder(tab, from, to)
  }
  let pendingPreview
  function mark(tab) {
    tab.dirty = true
    root.querySelector('.au-active .au-dot').hidden = false
    root.querySelector('[data-au="save"]').disabled = false
    const run = root.querySelector('[data-au="run"]')
    if (run) run.innerHTML = icon('play') + '保存并运行'
  }
  function updateOption(tab, index, field, value, coords = {}) {
    const i = Number(index)
    if (tab?.kind !== 'scene' || ctx.readonly || tab.busy || !Number.isInteger(i)
        || i < 0 || i >= tab.draft.steps.length) return false
    const scene = tab.draft
    const option = scene.options?.[i] ?? defaultStep()
    const operator = field === 'op' && coords.group === undefined
    if (scene.options?.[i + 1]?.op === 'else' && (field === 'reset' || (operator && (!value || value === 'else')))) {
      ctx.toast('请先修改下一步的 ELSE 条件，再解除分支。', 'error')
      render(true)
      return false
    }
    if (operator && value === 'else' && !canBeElse(scene, i)) {
      ctx.toast('ELSE 需要紧跟同一循环区段内的条件步骤。', 'error')
      render(true)
      return false
    }
    if (field === 'enabled') option.disabled = !value
    else if (field === 'loop' || field === 'loop_steps') {
      if (!editLoop(scene, i, option, field, value)) return false
    } else if (field === 'repeat' || field === 'delay_ms' || field === 'loop_count') {
      if (field === 'loop_count' && !option.loop_steps) return false
      // Leave intermediate input invalid until the user finishes the field.
      // A stored repeat of zero is the legacy default, not a valid edit.
      option[field] = !value.trim() || (field === 'repeat' && Number(value) === 0) ? value : Number(value)
    } else if (field !== 'reset' && !editCondition(option, field, value, coords)) return false
    alignedOptions(scene)[i] = field === 'reset' ? defaultStep() : option
    mark(tab)
    return true
  }
  root.oninput = event => {
    const { value, dataset: { field, index } } = event.target
    const tab = active(state)
    if (field === 'query') {
      state.query = value
      root.querySelector('.au-tree').innerHTML = tree(ctx)
    } else if (field === 'pick') root.querySelector('.au-options').innerHTML = picker(ctx.project, tab, value)
    else if (['repeat', 'delay_ms', 'loop_count', 'variable', 'expected'].includes(field)) {
      if (updateOption(tab, index, field, value, event.target.dataset)) {
        const label = root.querySelector(`[data-step="${Number(index)}"] .au-tune span`)
        if (label) label.textContent = stepSummary(tab.draft.options[Number(index)], tab.draft.options[Number(index) - 1])
        if (field === 'loop_count') {
          for (const count of root.querySelectorAll?.(`.au-cycle[data-index="${Number(index)}"] span`) || []) count.textContent = value || '—'
        }
        const plan = root.querySelector('.au-estimate')
        if (plan) plan.innerHTML = estimate(ctx.project, tab)
      }
    }
    else if (tab && !ctx.readonly && !tab.busy && ['name', 'text', 'folder'].includes(field)) {
      mark(tab)
      if (field === 'text') {
        tab.text = value
        tab.tableInfo = undefined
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
    const { value, checked, dataset: { field, index } } = event.target
    if (field === 'filter') { state.filter = value; render(); return }
    if (field === 'failed') { tab.failed = checked; render(); return }
    if (field === 'parallel' && canRun(ctx) && tab?.kind === 'suite' && !tab.busy) {
      tab.parallel = widths.includes(Number(value)) ? Number(value) : 1
      return render(true)
    }
    if (['op', 'enabled', 'loop', 'loop_steps'].includes(field)) {
      const next = field === 'enabled' || field === 'loop' ? checked : value
      if (!updateOption(tab, index, field, next, event.target.dataset)) return
      render(true)
      // Replacing the step markup removes the focused control. Keep keyboard
      // editing on the same step, including changes within a condition group.
      const { group, term } = event.target.dataset
      const coords = group === undefined ? '' : `[data-group="${Number(group)}"][data-term="${Number(term)}"]`
      const focus = field === 'loop' && checked ? 'loop_steps'
        : field === 'op' && value && value !== 'else' ? 'variable' : field
      root.querySelector(`[data-field="${focus}"][data-index="${Number(index)}"]${coords}`)?.focus({ preventScroll: true })
      return
    }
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
      if (act === 'open') {
        const item = allOf(ctx, kind).find(entry => entry.id === id)
        if (!item) throw Error('该资源已不存在')
        select(state, kind, id, item)
      }
      else if (act === 'home') state.kind = state.id = null
      else if (act === 'close') {
        const target = state.tabs.find(item => item.kind === kind && item.id === id)
        if (target.busy || (target.dirty && !confirm('关闭后将丢弃本标签未保存的修改，确定关闭？'))) return
        closeTab(state, target)
      } else if (act === 'download') return downloadReport(tab.draft)
      else if (act === 'source') select(state, 'data', tab.draft.dataset_id, byId(ctx.project, 'data', tab.draft.dataset_id))
      else if (act === 'request') return ctx.open('request', id)
      else if (tab?.kind === 'scene' && ['steps', 'data', 'graph'].includes(act)) {
        tab.data = act === 'data'
        tab.graph = act === 'graph'
      } else if (act === 'graph-step' && tab?.kind === 'scene') {
        const i = Number(index)
        if (!Number.isInteger(i) || i < 0 || i >= tab.draft.steps.length) return
        tab.graph = tab.data = tab.picker = false
        tab.settings = i
        render()
        const row = root.querySelector(`[data-step="${i}"]`)
        row?.classList?.add('au-arrived')
        row?.scrollIntoView?.({ block: 'nearest', inline: 'nearest' })
        row?.querySelector?.('.au-tune')?.focus({ preventScroll: true })
        return
      } else if (act === 'settings' && tab?.kind === 'scene') {
        tab.settings = tab.settings === Number(index) ? undefined : Number(index)
        return render(true)
      } else if (['add-group', 'add-term', 'delete-group', 'delete-term', 'ungroup'].includes(act)) {
        if (!updateOption(tab, index, act, null, button.dataset)) return
        render(true)
        if (act.startsWith('add-')) {
          const groups = tab.draft.options[Number(index)].groups
          const g = act === 'add-group' ? groups.length - 1 : Number(button.dataset.group)
          root.querySelector(`[data-field="variable"][data-group="${g}"][data-term="${groups[g].length - 1}"]`)?.focus()
        }
        return
      } else if (act === 'reset') {
        if (updateOption(tab, index, 'reset')) render(true)
        return
      } else if (act === 'stop-suite' && tab?.kind === 'suite' && tab.busy === 'run') {
        tab.stop = true
        return render(true)
      } else if (act === 'run' && ['scene', 'suite'].includes(tab?.kind) && !tab.busy) {
        await submit(ctx, state, tab, act)
        return
      }
      else if (ctx.readonly) return
      else if (act === 'new-request') return ctx.newRequest()
      else if (act === 'new-scene' || act === 'new-data' || act === 'new-suite') {
        const key = uid()
        if (act === 'new-data') select(state, 'data', key, { id: key, name: '未命名数据集', rows: [] }, true)
        else if (act === 'new-suite') select(state, 'suite', key, { id: key, name: '未命名套件', scene_ids: [], stop_on_fail: false }, true)
        else select(state, 'scene', key, { id: key, name: '未命名场景', folder: '', steps: [], data: [], dataset_id: '', stop_on_fail: false }, true)
      } else if (!tab || tab.busy) return
      else if (act === 'duplicate') {
        const item = snapshot(tab, ctx.project)
        item.id = uid()
        item.name += ' 副本'
        select(state, tab.kind, item.id, item, true)
      } else if (act === 'pick') tab.picker = !tab.picker
      else if (['save', 'delete'].includes(act)) {
        await submit(ctx, state, tab, act)
        return
      } else {
        const steps = stepIds(tab)
        const i = Number(index)
        if (act === 'format') tab.text = jsonText(parseDataset(tab.text))
        else if (act === 'add') {
          if (tab.kind === 'suite' && steps.includes(id)) return
          if (tab.kind === 'suite' && steps.length >= 100) throw Error('每个套件最多添加 100 个场景')
          steps.push(id)
        } else if (act === 'remove') {
          if (!Number.isInteger(i) || i < 0 || i >= steps.length) return
          const issue = tab.kind === 'scene' && moveIssue(tab.draft, i)
          if (issue) throw Error(issue)
          if (tab.draft.options?.length) tab.draft.options.splice(i, 1)
          steps.splice(i, 1)
          if (tab.settings === i) tab.settings = undefined
          else if (tab.settings > i) tab.settings--
        } else if (act === 'up' || act === 'down') {
          return reorder(tab, i, i + (act === 'up' ? -1 : 1), true)
        } else return
        tab.dirty = true
      }
      render(['remove', 'add'].includes(act))
      root.querySelector('.au-tab.au-active')?.scrollIntoView({ inline: 'nearest', block: 'nearest' })
      if (['new-data', 'new-scene', 'new-suite'].includes(act)) root.querySelector('[data-field="name"]').select()
      if (act === 'pick') root.querySelector('[data-field="pick"]')?.focus()
    } catch (err) { ctx.toast(err.message, 'error') }
  }
}
