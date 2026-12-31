import test from 'node:test'
import assert from 'node:assert/strict'
import { mountAutomation, parseDataset, renderAutomation, runScenario, validateRun } from '../automation.js'

// 对照 Rust runner 的数据解析样例，确保两端按字符串代入变量。
test('CSV 忽略 BOM 和列名外空白，保留引号内换行、逗号和空单元格', () => {
  const rows = parseDataset('\uFEFF sku ,qty,comment\r\nA17,2,"第一行,\r\n第二行"\r\nB,,"two ""quotes"""\r\n')
  assert.equal(rows.length, 2)
  assert.deepEqual({ ...rows[0] }, { sku: 'A17', qty: '2', comment: '第一行,\r\n第二行' })
  assert.deepEqual({ ...rows[1] }, { sku: 'B', qty: '', comment: 'two "quotes"' })
})

test('JSON 可用单个对象或对象数组，字段按字符串保存，保留原型同名列', () => {
  assert.deepEqual(parseDataset(' \t\n'), [])
  const [row] = parseDataset('{" sku ":"  ","qty":2,"vip":true,"note":null,"x":{"a":"b"}}')
  assert.deepEqual({ ...row }, { sku: '  ', qty: '2', vip: 'true', note: 'null', x: '{"a":"b"}' })
  const rows = parseDataset('[{"__proto__":"商品","constructor":3},{"colors":["红","蓝"]}]')
  assert.equal(Object.hasOwn(rows[0], '__proto__'), true)
  assert.equal(rows[0].__proto__, '商品')
  assert.equal(rows[0].constructor, '3')
  assert.equal(rows[1].colors, '["红","蓝"]')
})

test('拒绝仅含表头、字段空白或重复、缺列、多列及无效 JSON', () => {
  for (const input of [
    'a,b', 'a, \n1,2', ' a,a \n1,2', 'a,b\n1', 'a\n1,2',
    '[]', '[42]', '[{},null]', '[{}', '{" ":1}', '{" a ":1,"a":2}'
  ]) assert.throws(() => parseDataset(input), input)
})

test('按 UTF-8 字节数限制 8 MiB，两种格式均限制一万行', () => {
  assert.throws(() => parseDataset('{"名称":"' + '甲'.repeat(2_800_000) + '"}'))
  assert.equal(parseDataset('sku\n' + 'A\n'.repeat(10_000)).length, 10_000)
  assert.throws(() => parseDataset('sku\n' + 'A\n'.repeat(10_001)))
  assert.throws(() => parseDataset(JSON.stringify(Array(10_001).fill({ sku: 'A' }))))
})

function workspace() {
  const scene = {
    id: 'scene', name: '商品查询', steps: ['get', 'get'], data: [], dataset_id: '',
    folder: '', stop_on_fail: false
  }
  return {
    automation: {}, readonly: false, canRun: true, origins: ['https://shop.example'],
    meta: { id: 'cloud-project', name: '商店', role: 'editor', version: 7 },
    project: {
      id: 'embedded-project', name: '商店', modules: [], active_env: '', environments: [],
      requests: [{ id: 'get', name: '查商品', method: 'GET', url: 'https://shop.example/items' }],
      scenarios: [scene], datasets: [{ id: 'table', name: '商品编号', rows: [{ sku: 'A' }] }],
      reports: []
    }
  }
}

test('场景未配置数据时运行一轮，有静态数据时只按绑定的数据行数计算', () => {
  const { project } = workspace()
  const scene = project.scenarios[0]
  assert.equal(validateRun(project, scene), 2)
  scene.data = [{ sku: 'X' }, { sku: 'Y' }]
  assert.equal(validateRun(project, scene), 4)
  scene.dataset_id = 'table'
  project.datasets[0].rows = Array(50).fill({ sku: 'A' })
  assert.equal(validateRun(project, scene), 100)
  project.datasets[0].rows.push({ sku: 'B' })
  assert.throws(() => validateRun(project, scene))
})

test('空场景、接口已删除、数据集已删除或为空都拒绝运行', () => {
  const { project } = workspace()
  const scene = { ...project.scenarios[0], data: [{ sku: 'A' }] }
  assert.throws(() => validateRun(project, { ...scene, steps: [] }))
  assert.throws(() => validateRun(project, { ...scene, steps: ['get', 'missing'] }))
  assert.throws(() => validateRun(project, { ...scene, dataset_id: 'missing' }))
  project.datasets[0].rows = []
  assert.throws(() => validateRun(project, { ...scene, dataset_id: 'table' }))
})

test('执行使用云项目 ID 和场景 ID，响应报告原样保留', async () => {
  const ctx = workspace()
  const calls = []
  const report = { id: 'report', passed: false, steps: [{ state: 'fail', status: 422 }] }
  ctx.api = async (path, options) => { calls.push([path, options]); return report }
  assert.deepEqual(await runScenario(ctx, ctx.project.scenarios[0]), report)
  assert.equal(calls.length, 1)
  const [[path, { method, body }]] = calls
  assert.equal(path, '/api/projects/cloud-project/execute')
  assert.equal(method, 'POST')
  assert.equal(body.scenario_id, 'scene')
  assert.equal(Object.hasOwn(body, 'request'), false)
  assert.equal(Object.hasOwn(body, 'project'), false)
})

test('权限不足、无线上来源、行数乘步骤数超过 100 时均不调用服务端', async () => {
  for (const patch of [{ readonly: true }, { canRun: false }, { origins: [] }, {}]) {
    const ctx = { ...workspace(), ...patch }
    const scene = ctx.project.scenarios[0]
    if (!Object.keys(patch).length) scene.data = Array(51).fill({ sku: 'A' })
    let calls = 0
    ctx.api = async () => { calls++ }
    await assert.rejects(() => runScenario(ctx, scene))
    assert.equal(calls, 0)
  }
})

test('工作台可从空项目新建两类资源，只读时禁用或隐藏新建入口', () => {
  const ctx = workspace()
  ctx.project.scenarios = []
  ctx.project.datasets = []
  const editable = renderAutomation(ctx)
  assert.match(editable, /新建场景用例/)
  assert.match(editable, /新建测试数据/)
  assert.match(editable, /搜索/)
  const readonly = renderAutomation({ ...ctx, automation: {}, readonly: true, canRun: false })
  const createButtons = html => html.match(/<button\b[^>]*data-au="new-(?:scene|data)"[^>]*>/g) ?? []
  for (const action of ['new-scene', 'new-data']) {
    assert.ok(createButtons(editable).some(button => button.includes(action) && !button.includes('disabled')))
  }
  for (const button of createButtons(readonly)) assert.match(button, /\bdisabled\b/)
})

test('侧栏按文本显示场景和测试数据名称', () => {
  const ctx = workspace()
  ctx.project.scenarios[0].name = '查询 <draft>'
  ctx.project.datasets[0].name = '规格 <sample>'
  const html = renderAutomation(ctx)
  assert.match(html, /查询 &lt;draft&gt;/)
  assert.match(html, /规格 &lt;sample&gt;/)
  assert.doesNotMatch(html, /<(?:draft|sample)>/)
})

// Exercise the delegated events without a DOM library or a network connection.
function controls(ctx) {
  const notices = []
  const root = {
    querySelector: () => ({ select() {}, focus() {}, scrollIntoView() {} }),
  }
  ctx.toast = (text, kind) => notices.push({ text, kind })
  ctx.redraw = () => { root.innerHTML = renderAutomation(ctx) }
  ctx.redraw()
  mountAutomation(root, ctx)
  return {
    root, notices,
    click: (au, attrs = {}) => root.onclick({ target: { closest: () => ({ dataset: { au, ...attrs } }) } }),
    input: (field, value) => root.oninput({ target: { dataset: { field }, value } }),
    change: (field, value, checked) => root.onchange({ target: { dataset: { field }, value, checked } }),
  }
}

test('编排步骤，绑定静态数据，保存后按最新版本执行并安全展示断言结果', async () => {
  const ctx = workspace()
  ctx.project.requests.push({ id: 'update', name: '修改商品', method: 'PUT', url: 'https://shop.example/items/1' })
  const { root, click, input, change, notices } = controls(ctx)
  const calls = []
  ctx.save = async project => {
    ctx.project = project
    ctx.meta.version++
  }
  ctx.api = async (path, options) => {
    calls.push({ path, ...options })
    return {
      id: 'report', name: '测试', created: 10, passed: false,
      steps: [{ row: 0, step: 0, name: '查询', state: 'fail', status: 409, elapsed_ms: 7,
        checks: [{ passed: false, label: '<tag>', expected: '200', actual: '<script>' }] }],
    }
  }
  await click('new-scene')
  input('name', '追加测试')
  input('folder', '商品')
  await click('pick')
  await click('add', { id: 'update' })
  await click('add', { id: 'get' })
  await click('up', { index: '1' })
  change('stop', '', true)
  await click('data')
  change('source', 'table')
  assert.equal(ctx.project.scenarios.length, 1)
  await click('run')
  const scene = ctx.project.scenarios[1]
  assert.deepEqual(scene.steps, ['get', 'update'])
  assert.equal(scene.name, '追加测试')
  assert.equal(scene.folder, '商品')
  assert.equal(scene.stop_on_fail, true)
  assert.equal(scene.dataset_id, 'table')
  assert.deepEqual(calls, [{ path: '/api/projects/cloud-project/execute', method: 'POST',
    body: { scenario_id: scene.id, version: 8 } }])
  assert.match(root.innerHTML, /&lt;script&gt;/)
  assert.match(root.innerHTML, /&lt;tag&gt;/)
  assert.match(root.innerHTML, /未通过/)
  assert.equal(notices.at(-1).kind, 'error')
  assert.equal(ctx.automation.tabs[0].dirty, false)
})

test('非法表格或保存冲突保留测试草稿，禁止执行旧场景', async () => {
  const ctx = workspace()
  const { click, input, notices } = controls(ctx)
  let sends = 0, saves = 0
  ctx.save = async () => { saves++; throw Error('版本已改变') }
  ctx.api = async () => { sends++ }
  await click('open', { kind: 'scene', id: 'scene' })
  await click('data')
  input('text', 'sku,qty\nA')
  await click('run')
  assert.equal(saves, 0)
  assert.equal(notices.at(-1).kind, 'error')
  input('text', 'sku,qty\nA,3')
  await click('run')
  assert.equal(saves, 1)
  assert.equal(sends, 0)
  assert.equal(notices.at(-1).text, '版本已改变')
  assert.equal(ctx.automation.tabs[0].dirty, true)
  assert.equal(ctx.automation.tabs[0].text, 'sku,qty\nA,3')
  assert.deepEqual(ctx.project.scenarios[0].data, [])
})

test('引用的接口或静态数据尚未保存时，禁止按旧值执行', async () => {
  const ctx = workspace()
  const scene = ctx.project.scenarios[0]
  scene.dataset_id = 'table'
  const { click, input, notices } = controls(ctx)
  let sends = 0
  ctx.api = async () => { sends++ }
  ctx.tabs = [{ id: 'get', kind: 'request', dirty: true }]
  await click('open', { kind: 'scene', id: 'scene' })
  await click('run')
  assert.match(notices.at(-1).text, /引用的接口/)
  ctx.tabs.length = 0
  await click('open', { kind: 'data', id: 'table' })
  input('text', 'sku\nB')
  await click('open', { kind: 'scene', id: 'scene' })
  await click('run')
  assert.match(notices.at(-1).text, /静态数据/)
  assert.equal(sends, 0)
})

test('切换项目后，即使原项目保存成功也不再启动运行', async () => {
  const ctx = workspace()
  const { click, input } = controls(ctx)
  let current = true, sends = 0
  ctx.isCurrent = () => current
  ctx.save = async project => { ctx.project = project; current = false }
  ctx.api = async () => { sends++ }
  await click('open', { kind: 'scene', id: 'scene' })
  input('name', '改名')
  await click('run')
  assert.equal(ctx.project.scenarios[0].name, '改名')
  assert.equal(sends, 0)
})

test('报告按稳定场景 ID 返回，不通过重名场景猜测归属', async () => {
  const ctx = workspace()
  ctx.project.scenarios.push({ ...ctx.project.scenarios[0], id: 'other' })
  ctx.automation.reports = [{ id: 'r1', scene_id: 'scene', name: '旧名称', passed: true, created: 10, steps: [] }]
  const { root, click } = controls(ctx)
  await click('open', { kind: 'report', id: 'r1' })
  assert.match(root.innerHTML, /data-kind="scene" data-id="scene">[^]*查看场景/)
  ctx.project.scenarios.shift()
  ctx.redraw()
  assert.doesNotMatch(root.innerHTML, /查看场景/)
})

test('拖动序号可调整重复步骤顺序，草稿变更不污染已保存的项目', async () => {
  const ctx = workspace()
  ctx.project.requests.push({ id: 'patch', name: '修改商品', method: 'PATCH', url: 'https://shop.example/item' })
  ctx.project.scenarios[0].steps = ['get', 'patch', 'get']
  const { root, click } = controls(ctx)
  await click('open', { kind: 'scene', id: 'scene' })
  const row = step => ({ dataset: { step }, removeAttribute() {} })
  const start = row('1'), end = row('2')
  const event = { target: { closest: () => end }, preventDefault() {} }
  root.ondragstart({
    target: { closest: () => ({ closest: () => start }) },
    dataTransfer: { setData() {} },
  })
  root.ondragover(event)
  assert.equal(end.dataset.drop, 'after')
  root.ondrop(event)
  assert.deepEqual(ctx.automation.tabs[0].draft.steps, ['get', 'get', 'patch'])
  assert.deepEqual(ctx.project.scenarios[0].steps, ['get', 'patch', 'get'])
  assert.equal(ctx.automation.tabs[0].dirty, true)
})
