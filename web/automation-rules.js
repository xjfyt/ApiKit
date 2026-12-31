// Capture names and data columns are suggestions only. Never preview their values.
import { esc, icon } from './ui.js'
import { canBeElse, loopSettings, validateFlow } from './automation-flow.js'

const operators = { eq: '等于', ne: '不等于', contains: '包含', exists: '存在', missing: '不存在' }
const requiresValue = op => ['eq', 'ne', 'contains'].includes(op)
const empty = () => ({ variable: '', op: 'eq', expected: '' })
const limit = 8

function validateTerm(term, name) {
  if (typeof term?.op !== 'string' || !Object.hasOwn(operators, term.op)) throw Error(name + '的执行条件无效')
  const key = typeof term.variable === 'string' ? term.variable.trim() : ''
  if (!key || new TextEncoder().encode(key).length > 256 || /[{}\p{Cc}]/u.test(key)) {
    throw Error(name + '需要有效的变量名，请省略双花括号')
  }
  if (term.expected !== undefined && typeof term.expected !== 'string') throw Error(name + '的比较值应为文本')
}

export function validateOptions(scene) {
  const options = scene.options ?? []
  if (!Array.isArray(options) || options.length > scene.steps.length) throw Error('步骤设置与接口数量不匹配')
  options.forEach((option, index) => {
    const title = `第 ${index + 1} 步`
    if (!option || typeof option !== 'object' || Array.isArray(option)) throw Error(title + '缺少步骤设置')
    const { op = '', groups = [], repeat = 1, delay_ms = 0 } = option
    if (!Array.isArray(groups)) throw Error(title + '的条件组无效')
    if (op === 'groups') {
      if ((option.variable ?? '') !== '' || (option.expected ?? '') !== '') throw Error(title + '不能同时保留单条件字段')
      if (!groups.length || groups.length > limit) throw Error(title + '需要 1 至 8 组条件')
      groups.forEach((group, g) => {
        if (!Array.isArray(group) || !group.length || group.length > limit) throw Error(title + '每组需要 1 至 8 条条件')
        group.forEach((term, n) => validateTerm(term, title + ` · 第 ${g + 1} 组第 ${n + 1} 条`))
      })
    } else {
      if (groups.length) throw Error(title + '存在未启用的条件组')
      if (op !== '' && op !== 'else') validateTerm(option, title)
    }
    if (!Number.isInteger(repeat) || repeat < 0 || repeat > 100) throw Error(title + '的执行次数应为 1 至 100 的整数')
    if (!Number.isInteger(delay_ms) || delay_ms < 0 || delay_ms > 60000) throw Error(title + '的等待应为 0 至 60000 毫秒的整数')
  })
  return validateFlow(scene)
}

export function hasMaskedValue(option) {
  const masked = term => requiresValue(term?.op) && term.expected?.includes('{{__APIKIT_PRIVATE__}}')
  return option?.op === 'groups' ? option.groups.some(group => group.some(masked)) : masked(option)
}

// Never collapse a multi-clause expression into one comparison as a side effect.
export function editCondition(option, field, value, { group, term }) {
  const nested = option.op === 'groups'
  const rows = nested ? option.groups : undefined
  const g = Number(group), n = Number(term)
  const list = rows?.[g]
  if (field === 'add-group' && rows?.length < limit) rows.push([empty()])
  else if (field === 'delete-group' && list && rows.length > 1) rows.splice(g, 1)
  else if (field === 'add-term' && list?.length < limit) list.push(empty())
  else if (field === 'delete-term' && list?.[n] && list.length > 1) list.splice(n, 1)
  else if (field === 'ungroup' && rows?.length === 1 && rows[0].length === 1) {
    const { op, variable, expected } = rows[0][0]
    Object.assign(option, { op, variable, expected: expected ?? '' })
    delete option.groups
  } else if (field === 'op' && value === 'groups' && !nested && group === undefined) {
    const { variable = '', op, expected = '' } = option
    option.groups = [[op && op !== 'else' ? { variable, op, expected } : empty()]]
    Object.assign(option, { op: 'groups', variable: '', expected: '' })
  } else if (field === 'op' && value === 'else' && !nested && group === undefined) {
    Object.assign(option, { op: 'else', variable: '', expected: '' })
  } else {
    const target = nested ? list?.[n] : group === undefined && option
    if (!target || !['op', 'variable', 'expected'].includes(field)) return false
    if (target.op === 'else' && field !== 'op') return false
    if (field === 'op' && !Object.hasOwn(operators, value) && (nested || value !== '')) return false
    target[field] = value
  }
  return true
}

function comparison(term, attrs, nested, allowElse = false, paired = false) {
  const { variable, op = '', expected } = term
  const options = nested ? operators : { '': '始终执行', ...operators, groups: '组合条件', else: '否则（ELSE）' }
  const select = `<label>${nested ? '关系' : '执行条件'}<select data-field="op" ${attrs}>${Object.entries(options)
    .map(([key, text]) => `<option value="${key}"${op === key ? ' selected' : ''}${(key === 'else' && !allowElse) || (key === '' && paired) ? ' disabled' : ''}>${text}</option>`).join('')}</select></label>`
  const key = op && op !== 'else' ? `<label>变量名<input list="au-variables" spellcheck="false" data-field="variable" placeholder="例如 sku" value="${esc(variable)}" ${attrs}></label>` : ''
  const expectedField = requiresValue(op) ? `<label>比较值<input spellcheck="false" data-field="expected" placeholder="按原文比较，可留空" value="${esc(expected)}" ${attrs}></label>` : ''
  return (nested ? key + select : select + key) + expectedField
}

function groupsPanel(groups, index, locked) {
  const button = (act, title, coords = '', remove = false) => locked ? '' :
    `<button type="button" class="${remove ? 'icon-btn' : 'btn small ghost'}" data-au="${act}" data-index="${index}" ${coords}
      title="${title}" aria-label="${title}">${icon(remove ? 'close' : 'plus', 13)}${remove ? '' : title}</button>`
  return `<div class="au-conditions">
    ${groups.map((terms, g) => {
      const group = `data-group="${g}"`
      return `${g ? '<span class="au-or">或</span>' : ''}
        <section aria-label="条件组 ${g + 1}">
          <div class="row"><strong>条件组 ${g + 1}</strong><small>全部满足</small><span class="spacer"></span>
            ${terms.length < limit ? button('add-term', '添加条件', group) : ''}
            ${groups.length > 1 ? button('delete-group', '删除第 ' + (g + 1) + ' 组', group, true) : ''}
          </div>
          ${terms.map((term, n) => {
            const coords = group + ` data-term="${n}"`
            return `<div class="au-fields au-term">
              <span>${n ? '且' : '当'}</span>
              ${comparison(term, `data-index="${index}" ${coords}${locked ? ' disabled' : ''}`, true)}
              ${terms.length > 1 ? button('delete-term', '删除第 ' + (n + 1) + ' 条条件', coords, true) : ''}
            </div>`
          }).join('')}
        </section>`
    }).join('')}
    ${groups.length < limit ? button('add-group', '添加条件组') : ''}
  </div>`
}

export function stepSettings(option, i, locked, choices, scene) {
  const { op = '', repeat = 1, delay_ms = 0 } = option
  const attrs = `data-index="${i}"${locked ? ' disabled' : ''}`
  const nested = op === 'groups'
  const paired = scene.options?.[i + 1]?.op === 'else'
  const hint = op === 'else' ? '仅当上一步的 IF 条件不满足时执行。停用 IF 时同时跳过 ELSE。'
    : paired ? 'IF 与下一步 ELSE 共用本次判断结果。要解除配对，请先修改下一步的执行条件。'
    : op ? '变量名无需双花括号。可将下一步设为「否则（ELSE）」。' : ''
  // A malformed imported rule must stay invalid and allow an explicit reset.
  if (nested && (!Array.isArray(option.groups) || !option.groups.length || option.groups.length > limit ||
    option.groups.some(group => !Array.isArray(group) || !group.length || group.length > limit || group.some(term => !term)))) {
    return `<div class="au-settings row au-explain"><span class="au-bad">条件组无效</span>
      ${locked ? '' : `<button data-au="reset" data-index="${i}">恢复默认</button>`}</div>`
  }
  return `<div class="au-settings" id="step-settings-${i}">
    <div class="au-fields">
      ${nested ? `<div class="au-combine row">${icon('branch', 15)} 满足任一条件组
        ${!locked && option.groups.length === 1 && option.groups[0].length === 1
          ? `<button data-au="ungroup" data-index="${i}">切回单条件</button>` : ''}</div>`
        : comparison(option, attrs, false, canBeElse(scene, i), paired)}
      <label>执行次数<input type="number" min="1" max="100" step="1" data-field="repeat" value="${esc(repeat === 0 ? 1 : repeat)}" ${attrs}></label>
      <label>每次等待 (ms)<input type="number" min="0" max="60000" step="1" data-field="delay_ms" value="${esc(delay_ms)}" ${attrs}></label>
    </div>
    ${op && op !== 'else' ? `<datalist id="au-variables">${choices}</datalist>` : ''}
    ${nested ? groupsPanel(option.groups, i, locked) : ''}
    ${loopSettings(scene, i, attrs)}
    <div class="row au-explain">
      <span class="muted">${hint}每次执行前先等待，最多 60 秒。</span>
      ${locked ? '' : `<button data-au="reset" data-index="${i}">恢复默认</button>`}
    </div>
  </div>`
}

export function stepSummary(option, previous) {
  const condition = option.op === 'groups' ? 'IF ' + (option.groups?.length || 0) + ' 组条件'
    : option.op === 'else' ? 'ELSE' : option.op ? 'IF' : ''
  const status = option.disabled ? '已停用' : option.op === 'else' && previous?.disabled ? '随 IF 停用' : ''
  return [status, condition, option.repeat > 1 ? '×' + option.repeat : '',
    option.delay_ms > 0 ? option.delay_ms + ' ms' : ''].filter(Boolean).join(' · ') || '执行规则'
}
