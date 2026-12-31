import { esc, icon } from './ui.js'
import { validateOptions } from './automation-rules.js'

const previewLimit = 500
const link = '<span class="ag-link" aria-hidden="true"></span>'

// A quick request may have an address for a name. Don't surface URLs or condition values here.
function requestLabel(request) {
  if (!request) return '接口已删除'
  const name = String(request.name ?? '').trim()
  if (!name || /:\/\/|(?:^|\s)\/|\?|{{/.test(name)) return '未命名接口'
  const limit = 160
  if (name.length <= limit) return esc(name)
  // Bound the preview without splitting a UTF-16 surrogate pair.
  const prefix = Array.from(name.slice(0, (limit + 1) * 2))
  return esc(prefix.length > limit ? prefix.slice(0, limit).join('') + '…' : name)
}

function node(request, option, index, inactive = false) {
  const label = requestLabel(request)
  const method = /^(GET|HEAD|OPTIONS|POST|PUT|PATCH|DELETE|TRACE|CONNECT)$/.test(request?.method) ? request.method : 'HTTP'
  const off = inactive || option.disabled
  const info = off ? (inactive ? '随 IF 停用' : '已停用') : [
    option.repeat > 1 && `执行 ${option.repeat} 次`,
    option.delay_ms && `每次等待 ${option.delay_ms} ms`
  ].filter(Boolean).join(' · ')
  return `<button type="button" class="ag-node${off ? ' ag-off' : ''}${request ? '' : ' ag-missing'}"
    data-au="graph-step" data-index="${index}" title="定位到第 ${index + 1} 步 · ${label}">
    <span class="ag-number">${index + 1}</span>
    <span class="ag-detail">
      <span class="row">${request ? `<b class="au-method" data-method="${method}">${method}</b>` : ''}
        <span class="truncate">${label}</span>
      </span>${info ? `<small>${esc(info)}</small>` : ''}
    </span>${icon('chevron-right', 14)}
  </button>`
}

function fork(index, option, yes, no) {
  const rule = option.disabled ? '条件已停用' : option.op === 'groups' ? `满足任一组 · ${option.groups.length} 组` : '条件判断'
  return `<button type="button" class="ag-decision" data-au="graph-step" data-index="${index}"
      title="定位到第 ${index + 1} 步的条件">${icon('branch', 14)}${rule}</button>
    <div class="ag-fork">
      <div class="ag-lane"><span>IF · 成立</span>${link}${yes}</div>
      <div class="ag-lane"><span>${no ? 'ELSE · 否则' : '不成立'}</span>${link}${no || '<span class="ag-skip">跳过</span>'}</div>
    </div>`
}

function loop(start, length, count, contents) {
  const range = length > 1 ? `${start + 1}–${start + length}` : start + 1
  return `<div class="ag-loop">
    <button type="button" class="ag-repeat" data-au="graph-step" data-index="${start}"
      title="定位到第 ${start + 1} 步的循环设置">${icon('refresh', 14)} 循环 ${count} 轮 · 第 ${range} 步</button>
    ${link}${contents}${link}
    <span class="ag-return">全部完成后继续</span>
    <span class="ag-back" aria-hidden="true">${icon('arrow-up', 16)}</span>
  </div>`
}

function scaleControls() {
  return `<div class="ag-scale" role="group" aria-label="流程图缩放">
    ${[80, 100, 120].map(n => `<label><input type="radio" name="ag-scale" value="${n}"${n === 100 ? ' checked' : ''}>
      <span>${n}%</span></label>`).join('')}
  </div>`
}

// budget is HTML produced by the editor's estimate() formatter.
export function renderGraph(project, scene, budget = '') {
  const steps = scene.steps
  if (!steps?.length) return `<div class="au-empty-steps">${icon('branch', 24)}
    <strong>暂无流程</strong><span>在步骤列表添加接口后查看执行路径</span></div>`
  const requests = new Map((project.requests ?? []).map(request => [request.id, request]))
  let warning = ''
  try {
    validateOptions(scene)
  } catch (error) {
    warning = `<div class="ag-warning" role="alert">${icon('alert', 16)}${esc(error.message)}。请先修正设置，当前仅列出步骤。</div>`
  }
  const options = warning ? [] : scene.options ?? []
  const step = (i, off) => node(requests.get(steps[i]), options[i] ?? {}, i, off)
  const blocks = []
  let index = 0
  // Draw each loop once. Stop at the last whole block, keeping IF and ELSE together.
  while (index < Math.min(previewLimit, steps.length)) {
    const start = index
    const { loop_steps: length, loop_count: count } = options[start] ?? {}
    const end = start + (length || (options[start + 1]?.op === 'else' ? 2 : 1))
    if (end > previewLimit) break
    const rows = []
    while (index < end) {
      const position = index++
      const rule = options[position]
      const yes = step(position)
      const no = options[index]?.op === 'else' ? step(index++, rule.disabled) : ''
      rows.push(rule?.op ? fork(position, rule, yes, no) : yes)
    }
    blocks.push(length ? loop(start, length, count, rows.join(link)) : rows[0])
  }
  if (index < steps.length) {
    blocks.push(`<button type="button" class="ag-more" data-au="graph-step" data-index="${index}">
      另有 ${steps.length - index} 步，前往第 ${index + 1} 步 ${icon('arrow-right', 14)}</button>`)
  } else if (!warning) blocks.push(`<span class="ag-terminal">${icon('stop', 13)}结束</span>`)
  if (!warning) blocks.unshift(`<span class="ag-terminal">${icon('play', 13)}开始</span>`)
  const preview = index < steps.length ? ` · 最多预览 ${previewLimit} 步` : ''
  return `<section class="ag-graph" aria-label="场景流程图">
    <div class="ag-tools">
      <div class="ag-info">
        <span>共 ${steps.length} 步${preview}</span>
        ${budget ? `<span role="status" class="au-estimate">${budget}</span>` : ''}
        <span>点击节点定位</span>
      </div>
      ${scaleControls()}
    </div>
    ${warning}
    <div class="ag-canvas" tabindex="0" role="region" aria-label="执行路径">
      <div class="ag-flow${warning ? ' ag-list' : ''}">${blocks.join(warning ? '' : link)}</div>
    </div>
  </section>`
}
