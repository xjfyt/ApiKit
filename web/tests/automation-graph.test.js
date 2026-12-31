import test from 'node:test'
import assert from 'node:assert/strict'
import { renderGraph } from '../automation-graph.js'

const project = { requests: [
  { id: 'find', method: 'GET', name: '查询商品', url: 'https://shop.invalid/item?key=private' },
  { id: 'save', method: 'PUT', name: '修改商品' }
] }
const rule = { op: 'eq', variable: 'privateName', expected: 'privateValue' }
const otherwise = { op: 'else' }
const indices = html => [...html.matchAll(/data-au="graph-step" data-index="(\d+)"/g)].map(m => Number(m[1]))

test('空场景给出引导，旧场景保留同一接口的每个位置，删除的接口也能点击定位', () => {
  const empty = renderGraph(project, { steps: [] })
  assert.match(empty, /暂无流程/)
  assert.deepEqual(indices(empty), [])
  const html = renderGraph(project, { steps: ['find', 'removed', 'find'] })
  assert.deepEqual(indices(html), [0, 1, 2])
  assert.match(html, /开始.*查询商品.*接口已删除.*查询商品.*结束/s)
  assert.doesNotMatch(html, /ag-fork|ag-loop|removed|private/)
  assert.match(html, /value="80".*value="100" checked.*value="120"/s)
})

test('组合条件分列展示 IF 和 ELSE，回到后续步骤时不展开循环或重复次数', () => {
  const scene = {
    steps: ['find', 'save', 'find', 'save', 'find'],
    options: [
      { loop_steps: 3, loop_count: 100 },
      { op: 'groups', groups: [[rule], [rule, rule]], repeat: 3, delay_ms: 25 },
      otherwise,
      { ...rule, loop_steps: 1, loop_count: 2 }
    ]
  }
  const snapshot = structuredClone(scene)
  const html = renderGraph(project, scene)
  assert.deepEqual(scene, snapshot)
  // Loop and condition badges target the first step of their own block.
  assert.deepEqual(indices(html), [0, 0, 1, 1, 2, 3, 3, 3, 4])
  assert.match(html, /循环 100 轮 · 第 1–3 步.*满足任一组 · 2 组.*IF · 成立.*修改商品.*执行 3 次 · 每次等待 25 ms.*ELSE · 否则.*查询商品.*ag-back/s)
  assert.match(html, /循环 2 轮 · 第 4 步.*不成立.*跳过.*ag-back.*查询商品.*结束/s)
  assert.equal((html.match(/class="ag-fork"/g) || []).length, 2)
  assert.doesNotMatch(html, /private|shop\.invalid|role="alert"/)
})

test('流程图标题沿用编排页的已转义预算提示，未提供时不占空间', () => {
  const scene = { steps: ['find'] }
  const budget = '<span class="au-bad">超出上限 &amp; 请调整</span>'
  const html = renderGraph(project, scene, budget)
  assert.ok(html.includes(`<span role="status" class="au-estimate">${budget}</span>`))
  assert.doesNotMatch(renderGraph(project, scene), /au-estimate/)
})

test('停用 IF 后两支均不执行，节点仍可定位，不泄漏地址、条件或未转义的 HTML', () => {
  const html = renderGraph({ requests: [
    { id: 'a', method: 'GET', name: '<strong>报价 & 数量</strong>' },
    { id: 'b', method: 'privateMethod', name: 'GET https://private.invalid/api' }
  ] }, { steps: ['a', 'b'], options: [{ ...rule, disabled: true }, otherwise] })
  assert.deepEqual(indices(html), [0, 0, 1])
  assert.match(html, /条件已停用.*&lt;strong&gt;报价 &amp; 数量&lt;\/strong&gt;.*已停用.*未命名接口.*随 IF 停用/s)
  assert.doesNotMatch(html, /private|<strong>| disabled/)
})

test('非法草稿只列可定位的步骤，不绘制错误的分支或回路', () => {
  for (const options of [
    [otherwise],
    [{ ...rule, loop_steps: 1, loop_count: 2 }, otherwise],
    [{ loop_steps: 2, loop_count: 2 }, { loop_steps: 1, loop_count: 2 }],
    [{ loop_steps: -1, loop_count: 2 }],
    [{ op: 'groups', groups: [{}] }]
  ]) {
    const html = renderGraph(project, { steps: ['find', 'save'], options })
    assert.match(html, /role="alert"/)
    assert.deepEqual(indices(html), [0, 1])
    assert.doesNotMatch(html, /ag-link|ag-loop|ag-fork|ag-terminal|private/)
  }
})

test('超长接口名称限制到 160 个字符，保留表情并转义悬浮提示', () => {
  const prefix = '"' + 'a'.repeat(158) + '📦'
  const html = renderGraph({ requests: [{ id: 'one', method: 'POST', name: prefix + 'b'.repeat(5000) }] }, { steps: ['one'] })
  assert.match(html, /title="定位到第 1 步 · &quot;a{158}📦…"/)
  assert.match(html, /class="truncate">&quot;a{158}📦…<\/span>/)
  assert.doesNotMatch(html, /bbbb/)
})

test('超长场景在完整区段之前截断，剩余部分可直接定位到首个未显示步骤', () => {
  const options = Array.from({ length: 499 }, () => ({}))
  const steps = Array(10000).fill('find')
  for (const tail of [[rule, otherwise], [{ loop_steps: 10, loop_count: 100 }]]) {
    const html = renderGraph(project, { steps, options: options.concat(tail) })
    assert.equal(indices(html).length, 500)
    assert.match(html, /最多预览 500 步/)
    assert.match(html, /class="ag-more" data-au="graph-step" data-index="499".*另有 9501 步/s)
    assert.doesNotMatch(html, /ag-fork|ag-loop|结束/)
  }
})
