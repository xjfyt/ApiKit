// All references use step positions. A single request ID can occur in both branches.
import { esc, icon } from './ui.js'

const startsLoop = option => {
  const { loop_steps = 0, loop_count = 0 } = option || {}
  return loop_steps !== 0 || loop_count !== 0
}
const isIf = option => !!option?.op && option.op !== 'else'

export function validateFlow(scene) {
  const options = scene.options || [], steps = scene.steps
  const ranges = new Array(steps.length)
  options.forEach((option, index) => {
    const title = `第 ${index + 1} 步`
    if (option.op === 'else') {
      if (!isIf(options[index - 1])) throw Error(title + '的 ELSE 必须紧跟有条件的步骤')
      if (ranges[index] !== ranges[index - 1] || startsLoop(option)) throw Error(title + '的 ELSE 不能跨越循环边界')
      if ((option.variable ?? '') !== '' || (option.expected ?? '') !== '') throw Error(title + '的 ELSE 不能设置额外条件')
    }
    if (!startsLoop(option)) return
    const { loop_steps: length, loop_count: count } = option
    if (!Number.isInteger(length) || length < 1 || length > 10000 || index + length > steps.length) throw Error(title + '的循环区段超出场景范围')
    if (!Number.isInteger(count) || count < 2 || count > 100) throw Error(title + '的循环轮数应为 2 至 100 的整数')
    if (ranges[index]) throw Error(title + '的循环区段与前一个循环重叠')
    ranges.fill({ start: index, count }, index, index + length)
  })
  return ranges
}

// Test a proposed move without mutating the draft, including cases where an
// ELSE would silently bind to a different, otherwise valid IF.
export function moveIssue(scene, from, to) {
  if (!scene.options?.length) return
  const removing = to === undefined
  const at = i => {
    if (removing) return i > from ? i - 1 : i
    if (i === from) return to
    if (i > from && i <= to) return i - 1
    if (i >= to && i < from) return i + 1
    return i
  }
  for (const [i, option] of scene.options.entries()) {
    if (option?.op === 'else' && (removing ? from === i - 1 : at(i) !== at(i - 1) + 1)) {
      return '请先将第 ' + (i + 1) + ' 步的 ELSE 改为独立条件，再调整分支。'
    }
    if (!option || !startsLoop(option)) continue
    const length = option.loop_steps
    if (!Number.isInteger(length) || length < 1 || i + length > scene.steps.length) return '请先修复无效的循环区段。'
    const start = at(i)
    for (let index = i; index < i + length; index++) {
      if ((removing && index === from) || at(index) < start || at(index) >= start + length) {
        return '请先关闭第 ' + (i + 1) + ' 步的循环区段，再调整区段边界。'
      }
    }
  }
}

function parentLoop(scene, i) {
  const options = scene.options || []
  for (let n = i - 1; n >= 0; n--) {
    if (options[n]?.loop_steps > i - n) return n
  }
}

export function canBeElse(scene, i) {
  const options = scene.options || []
  const previous = options[i - 1]
  if (!isIf(previous) || startsLoop(options[i]) || options[i + 1]?.op === 'else') return false
  if (startsLoop(previous)) return previous.loop_steps >= 2
  return parentLoop(scene, i - 1) === parentLoop(scene, i)
}

// Avoid offering a loop end between IF and ELSE or inside an existing loop.
function loopLengths(scene, i) {
  const options = scene.options || [], steps = scene.steps
  const lengths = []
  if (options[i]?.op === 'else' || parentLoop(scene, i) !== undefined) return lengths
  for (let end = i; end < Math.min(steps.length, i + 10000); end++) {
    if (end > i && startsLoop(options[end])) break
    if (options[end + 1]?.op !== 'else') lengths.push(end - i + 1)
  }
  return lengths
}

export function loopCaption(scene, start) {
  const { loop_steps, loop_count } = scene.options[start]
  const range = loop_steps === 1 ? start + 1 : `${start + 1}–${start + loop_steps}`
  return `<button class="au-cycle" data-au="graph-step" data-index="${start}" title="查看第 ${start + 1} 步的循环设置">
    ${icon('refresh', 13)}第 ${range} 步 · <span>${esc(loop_count)}</span> 轮</button>`
}

export function editLoop(scene, i, option, field, value) {
  if (field === 'loop' && !value) {
    delete option.loop_steps
    delete option.loop_count
    return true
  }
  const lengths = loopLengths(scene, i)
  if (!lengths.length) return false
  if (field === 'loop' && !startsLoop(option)) {
    Object.assign(option, { loop_steps: lengths[0], loop_count: 2 })
  } else if (field === 'loop_steps' && startsLoop(option) && lengths.includes(Number(value))) {
    option.loop_steps = Number(value)
  } else return false
  return true
}

export function loopSettings(scene, i, attrs) {
  const option = scene.options?.[i] || {}
  const enabled = startsLoop(option)
  const start = parentLoop(scene, i)
  if (!enabled && start !== undefined) {
    const { loop_steps, loop_count } = scene.options[start]
    return `<div class="au-loop row">${icon('refresh', 14)}
      <button data-au="graph-step" data-index="${start}">循环区段 · 第 ${start + 1} 至 ${start + Number(loop_steps)} 步 · ${esc(loop_count)} 轮</button></div>`
  }
  if (!enabled && option.op === 'else') return ''
  const lengths = enabled ? loopLengths(scene, i) : []
  const ends = lengths.map(n => `<option value="${n}"${option.loop_steps === n ? ' selected' : ''}>${n === 1 ? '仅本步' : '至第 ' + (i + n) + ' 步'}</option>`)
  if (enabled && !lengths.includes(option.loop_steps)) ends.unshift('<option selected disabled>区段无效</option>')
  return `<div class="au-loop row">
    <label class="row"><input type="checkbox" data-field="loop"${enabled ? ' checked' : ''} ${attrs}>循环区段</label>
    ${enabled ? `<label>从第 ${i + 1} 步<select data-field="loop_steps" ${attrs}>${ends.join('')}</select></label>
      <label>共<input type="number" min="2" max="100" step="1" data-field="loop_count" value="${esc(option.loop_count)}" ${attrs}>轮</label>
      <span class="muted">每轮重新判断条件</span>` : '<span class="muted">从本步起，连续执行一组步骤。</span>'}
  </div>`
}
