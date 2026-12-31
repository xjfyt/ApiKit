import test from 'node:test'
import assert from 'node:assert/strict'
import { renderTrend } from '../automation-trend.js'

function run(id, duration_us, extra = {}) {
  return { id, duration_us, name: '同名', created: 35, scene_id: 'sku', passed: true, steps: [], ...extra }
}

function chart(runs, selected = runs[0]) {
  const ctx = { automation: { reports: runs } }
  return renderTrend(ctx, structuredClone(selected))
}

const targets = html => [...html.matchAll(/data-au="open" data-kind="report" data-id="([^"]+)"/g)].map(m => m[1])

test('场景改名后按编号关联，同秒完成保留先后顺序，不改动原报告', () => {
  const runs = [
    run('now', 1210),
    run('unrelated', 2_000_000, { scene_id: 'other' }),
    run('old', 490, { name: '旧名称', passed: false }),
    run('first', 500),
  ]
  const snapshot = structuredClone(runs)
  const html = chart(runs)
  assert.deepEqual(targets(html), ['first', 'old', 'now'])
  assert.match(html, /最近 3 次 · 2 次通过/)
  assert.match(html, /最高 1.21 ms/)
  assert.match(html, /当前耗时较前次 \+720 μs/)
  assert.match(html, /未通过 · 490 μs/)
  assert.equal((html.match(/aria-current="true"/g) || []).length, 1)
  const previous = chart(runs, runs[2])
  assert.match(previous, /data-id="old"\s+class="au-trend-run au-bad" aria-current="true"/)
  assert.match(previous, /当前耗时较前次 −10 μs/)
  assert.deepEqual(runs, snapshot)
})

test('不串联套件与场景，缺少关联标识、历史不足或已淘汰的报告不显示趋势', () => {
  const suite = { scene_id: '', suite_id: 'sku', scenes: [] }
  const runs = [run('suite-a', 8000, suite), run('scene', 40), run('suite-b', 8000, suite)]
  assert.deepEqual(targets(chart(runs)), ['suite-b', 'suite-a'])
  assert.match(chart(runs), /套件内场景合计/)
  assert.match(chart(runs), /与前次相同/)
  assert.equal(chart(runs, runs[1]), '')
  assert.equal(chart([run('a', 2, { scene_id: '' }), run('b', 1, { scene_id: '' })]), '')
  const history = Array.from({ length: 22 }, (_, n) => run('item' + n, 200))
  assert.equal(targets(chart(history)).length, 20)
  assert.equal(chart(history, history[20]), '')
})

test('缺少计时用横线占位，不累加请求时长或跨过缺失的报告比较', () => {
  const old = run('old', undefined, { steps: [{ elapsed_ms: 412 }] })
  const html = chart([run('active', 1000), old, run('first', 10)])
  assert.match(html, /无耗时记录/)
  assert.match(html, /横线表示缺少计时/)
  assert.match(html, /最高 1 ms/)
  assert.doesNotMatch(html, /412 ms|较前次|与前次相同/)
  const missing = chart([old, run('bad', -19), run('zero', 0)])
  assert.equal((missing.match(/class="au-trend-gap"/g) || []).length, 3)
  assert.doesNotMatch(missing, /NaN|Infinity|最高|height:/)
})

test('趋势只呈现时间、状态和已转义的报告定位标识', () => {
  const html = chart([run('a"><i>', '15" onfocus="other', {
    name: 'PRIVATE', reason: 'PRIVATE', steps: [{ error: 'PRIVATE' }],
  }), run('earlier', 300)])
  assert.match(html, /data-id="a&quot;&gt;&lt;i&gt;"/)
  assert.doesNotMatch(html, /PRIVATE|onfocus/)
})

test('选择历史图表上的报告保留编辑中的场景草稿，且不会重新执行', async () => {
  const { mountAutomation, renderAutomation } = await import('../automation.js')
  const reports = [run('newer', 3100), run('older', 100)]
  const untouched = { id: 'sku', kind: 'scene', dirty: true, draft: { name: '未保存' } }
  const ctx = {
    project: { scenarios: [], suites: [], datasets: [] },
    automation: {
      reports, kind: 'report', id: reports[0].id,
      tabs: [untouched, { kind: 'report', id: reports[0].id, draft: reports[0] }],
    },
  }
  const root = {
    innerHTML: renderAutomation(ctx),
    querySelector: () => ({ scrollIntoView() {} }),
  }
  mountAutomation(root, ctx)
  const button = chart(reports).match(/<button[^>]+>/)[0]
  const dataset = Object.fromEntries([...button.matchAll(/data-(\w+)="([^"]+)"/g)].map(m => [m[1], m[2]]))
  await root.onclick({ target: { closest: () => ({ dataset }) } })
  assert.equal(ctx.automation.id, 'older')
  assert.equal(ctx.automation.kind, 'report')
  assert.equal(ctx.automation.tabs.length, 3)
  assert.equal(ctx.automation.tabs[0].draft.name, '未保存')
  assert.ok(ctx.automation.tabs[0].dirty)
  assert.deepEqual(ctx.automation.tabs[2].draft, reports[1])
  assert.notEqual(ctx.automation.tabs[2].draft, reports[1])
})
