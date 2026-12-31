// Reports are retained per workspace in completion order. Their stable IDs
// survive renames, while names and second-resolution timestamps may collide.
import { esc, icon } from './ui.js'

function target(report) {
  if (report.scene_id) return 'scene_id'
  if (report.suite_id) return 'suite_id'
}

const time = report => Number.isSafeInteger(report?.duration_us) && report.duration_us > 0
  ? report.duration_us : null
const duration = us => us < 1000 ? us + ' μs' : us / 1000 + ' ms'

function comparison(current, previous) {
  if (!time(current) || !time(previous)) return ''
  const delta = time(current) - time(previous)
  return delta ? '较前次 ' + (delta > 0 ? '+' : '−') + duration(Math.abs(delta)) : '与前次相同'
}

function column(run, index, peak, selected) {
  const us = time(run)
  const stamp = new Date(run.created * 1000)
  const label = [
    '第 ' + (index + 1) + ' 次',
    Number.isFinite(stamp.getTime()) && stamp.toLocaleString('zh-CN', { hour12: false }),
    run.passed ? '通过' : '未通过',
    us ? duration(us) : '无耗时记录',
  ].filter(Boolean).join(' · ')
  const bar = us
    ? `<i class="au-trend-bar" style="height:${us / peak * 100}%"></i>`
    : '<i class="au-trend-gap"></i>'
  return `<button type="button" data-au="open" data-kind="report" data-id="${esc(run.id)}"
    class="au-trend-run ${run.passed ? 'au-ok' : 'au-bad'}" aria-current="${selected}"
    title="${esc(label)}" aria-label="查看报告 · ${esc(label)}">
    <span aria-hidden="true">${bar}</span>${icon(run.passed ? 'check' : 'close', 13)}
  </button>`
}

export function renderTrend(ctx, report) {
  const key = target(report)
  if (!key || !report.id) return ''
  const runs = ctx.automation.reports.slice(0, 20)
    .filter(item => item.id && target(item) === key && item[key] === report[key])
    .reverse()
  const selected = runs.findIndex(item => item.id === report.id)
  if (runs.length < 2 || selected === -1) return ''
  const peak = Math.max(...runs.map(item => time(item) ?? 0))
  const change = comparison(runs[selected], runs[selected - 1])
  const metric = key === 'scene_id' ? '场景总耗时' : '套件内场景合计'
  const passes = runs.filter(run => run.passed).length
  return `<section class="card au-trend" aria-label="${metric}趋势">
    <div class="row">
      ${icon('history', 15)}<strong>${metric}</strong>
      <span>最近 ${runs.length} 次 · ${passes} 次通过</span>
      <span class="spacer"></span>
      ${change ? `<span class="au-trend-delta">当前耗时${change}</span>` : ''}
    </div>
    <div class="au-trend-scroll">
      <div class="au-trend-chart" role="group" aria-label="按完成时间从早到晚排列，选择一次运行查看报告">
        ${runs.map((run, index) => column(run, index, peak, index === selected)).join('')}
      </div>
    </div>
    <div class="row au-trend-footer">
      <span>从早到晚 · 点击查看报告</span>
      ${runs.some(item => !time(item)) ? '<span>横线表示缺少计时</span>' : ''}
      <span class="spacer"></span>${peak ? `<span>最高 ${duration(peak)}</span>` : ''}
    </div>
  </section>`
}
