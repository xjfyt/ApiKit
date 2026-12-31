import test from 'node:test'
import assert from 'node:assert/strict'
import { mountAutomation, openAutomation, parseDataset, renderAutomation, runScenario, validateRun } from '../automation.js'
import { searchProject } from '../state.js'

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
      id: 'embedded-project', name: '商店', modules: [], models: {}, documents: [], active_env: '', environments: [],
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

test('空项目可新建场景、数据和套件，只读时禁用或隐藏新建入口', () => {
  const ctx = workspace()
  ctx.project.scenarios = []
  ctx.project.datasets = []
  const editable = renderAutomation(ctx)
  assert.match(editable, /新建场景用例/)
  assert.match(editable, /新建测试数据/)
  assert.match(editable, /搜索/)
  const readonly = renderAutomation({ ...ctx, automation: {}, readonly: true, canRun: false })
  const createButtons = html => html.match(/<button\b[^>]*data-au="new-(?:scene|data|suite)"[^>]*>/g) ?? []
  for (const action of ['new-scene', 'new-data', 'new-suite']) {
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
    input: (field, value, index, coords) => root.oninput({ target: { dataset: { field, index, ...coords }, value } }),
    change: (field, value, checked, index, coords) => root.onchange({ target: { dataset: { field, index, ...coords }, value, checked } }),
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
  ctx.project.scenarios[0].options = [{}, { repeat: 2 }]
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
  assert.equal(ctx.automation.tabs[0].draft.options[2].repeat, 2)
  assert.equal(ctx.project.scenarios[0].options[1].repeat, 2)
  assert.deepEqual(ctx.project.scenarios[0].steps, ['get', 'patch', 'get'])
  assert.equal(ctx.automation.tabs[0].dirty, true)
})

test('按数据行和启用步骤的执行次数估计上限，条件不提前求值', () => {
  const { project } = workspace()
  const scene = project.scenarios[0]
  scene.data = [{ sku: 'A' }, { sku: 'B' }]
  scene.options = [{ repeat: 0 }, { op: 'eq', variable: 'sku', expected: 'A', repeat: 49 }]
  assert.equal(validateRun(project, scene), 100)
  scene.options[1].repeat++
  assert.throws(() => validateRun(project, scene))
  scene.options[0] = { disabled: true, delay_ms: 60000 }
  assert.equal(validateRun(project, scene), 100)
  scene.options[1].delay_ms = 901
  assert.throws(() => validateRun(project, scene))
  scene.options[1].delay_ms = 899
  assert.equal(validateRun(project, scene), 100)
  project.requests[0].wait_ms = 1
  assert.throws(() => validateRun(project, scene))
  scene.options[1] = { disabled: true }
  assert.throws(() => validateRun(project, scene))
})

test('条件使用裸变量名，重复次数与等待时间必须是范围内的整数', () => {
  const { project } = workspace()
  const scene = project.scenarios[0]
  for (const options of [
    { repeat: -1 }, { repeat: 2.5 }, { repeat: 101 }, { delay_ms: -1 }, { delay_ms: 60001 },
    { delay_ms: 0.5 }, { op: 'eq', variable: ' ' }, { op: 'ne', variable: '{{sku}}' },
    { op: 'exists', variable: '甲'.repeat(86) }, { op: 'missing', variable: 'a\nb' },
    { op: 'unknown', variable: 'sku' }
  ]) assert.throws(() => validateRun(project, { ...scene, options: [options] }), JSON.stringify(options))
  for (const op of ['eq', 'ne', 'contains', 'exists', 'missing']) {
    scene.options = [{ op, variable: 'sku', delay_ms: 60000, expected: '{{保留原文}}' }]
    assert.equal(validateRun(project, scene), 2)
  }
})

test('已脱敏的比较值不能用于条件判断，停用步骤不参与判断', () => {
  const { project } = workspace()
  const scene = project.scenarios[0]
  scene.options = [{ op: 'eq', variable: 'sku', expected: '前缀{{__APIKIT_PRIVATE__}}' }]
  assert.throws(() => validateRun(project, scene))
  scene.options[0].disabled = true
  assert.equal(validateRun(project, scene), 1)
})

test('网页场景最多产生 100 条逻辑记录，停用的步骤也占一条', () => {
  const { project } = workspace()
  const scene = project.scenarios[0]
  scene.data = Array(50).fill({ sku: 'A' })
  scene.options = [{ disabled: true }]
  assert.equal(validateRun(project, scene), 50)
  scene.steps.push('get')
  scene.options.push({ disabled: true })
  assert.throws(() => validateRun(project, scene))
})

test('相同接口的条件、启用状态和延时跟随步骤移动，保存保留字面量', async () => {
  const ctx = workspace()
  const { click, input, change, root } = controls(ctx)
  ctx.save = async project => { ctx.project = project }
  await click('open', { kind: 'scene', id: 'scene' })
  await click('settings', { index: '0' })
  assert.match(root.innerHTML, /data-field="op"/)
  assert.doesNotMatch(root.innerHTML, /data-field="expected"/)
  change('op', 'contains', false, '0')
  assert.match(root.innerHTML, /data-field="expected"/)
  input('variable', 'sku', '0')
  input('expected', ' <draft>{{sku}} ', '0')
  input('repeat', '3', '0')
  input('delay_ms', '200', '0')
  change('enabled', '', false, '1')
  await click('down', { index: '0' })
  assert.match(root.innerHTML, /&lt;draft&gt;/)
  assert.doesNotMatch(root.innerHTML, /<draft>/)
  assert.equal(ctx.automation.tabs[0].draft.options[0].disabled, true)
  await click('remove', { index: '0' })
  await click('save')
  const { options, steps } = ctx.project.scenarios[0]
  assert.deepEqual(steps, ['get'])
  assert.equal(options.length, 1)
  const { variable, op, expected, repeat, delay_ms } = options[0]
  assert.deepEqual([variable, op, expected, repeat, delay_ms], ['sku', 'contains', ' <draft>{{sku}} ', 3, 200])
  assert.ok(!options[0].disabled)
})

test('未完成的数字输入不会回退到默认值并误运行', async () => {
  const ctx = workspace()
  const { click, input, notices } = controls(ctx)
  let writes = 0, sends = 0
  ctx.save = async () => { writes++ }
  ctx.api = async () => { sends++ }
  await click('open', { kind: 'scene', id: 'scene' })
  await click('settings', { index: '0' })
  input('repeat', '', '0')
  await click('run')
  assert.equal(notices.at(-1).kind, 'error')
  assert.equal(ctx.automation.tabs[0].dirty, true)
  assert.deepEqual([writes, sends], [0, 0])
})

test('执行条件只建议测试数据字段与此前启用步骤的提取名', async () => {
  const ctx = workspace()
  const scene = ctx.project.scenarios[0]
  ctx.project.requests[0].rules = [{ op: 'capture', expected: 'itemId' }]
  ctx.project.requests.push({ id: 'later', name: '下一步', method: 'GET', url: 'https://shop.example/items', rules: [{ capture: 'futureKey' }] })
  scene.steps = ['get', 'later']
  scene.data = [{ '<sku>': 'sample-only' }]
  const { root, click, change } = controls(ctx)
  await click('open', { kind: 'scene', id: 'scene' })
  await click('settings', { index: '1' })
  change('op', 'exists', false, '1')
  assert.match(root.innerHTML, /<option value="itemId">/)
  assert.match(root.innerHTML, /<option value="&lt;sku&gt;">/)
  assert.doesNotMatch(root.innerHTML, /futureKey|sample-only/)
  change('enabled', '', false, '0')
  assert.doesNotMatch(root.innerHTML, /itemId/)
})

test('恢复默认只改动选中的步骤，其他步骤和已保存配置保持不变', async () => {
  const ctx = workspace()
  const scene = ctx.project.scenarios[0]
  scene.options = [{ disabled: true, repeat: 4, variable: 'sku', op: 'eq', expected: 'A', delay_ms: 200 }, { repeat: 3 }]
  const { click } = controls(ctx)
  await click('open', { kind: 'scene', id: 'scene' })
  await click('settings', { index: '0' })
  await click('reset', { index: '0' })
  const [tab] = ctx.automation.tabs
  assert.equal(tab.dirty, true)
  assert.deepEqual(tab.draft.options, [
    { disabled: false, repeat: 1, variable: '', op: '', expected: '', delay_ms: 0 }, { repeat: 3 }
  ])
  assert.equal(scene.options[0].disabled, true)
})

test('执行者只能运行已保存的场景，不能编辑步骤或执行改写后的草稿', async () => {
  const ctx = workspace()
  ctx.readonly = true
  ctx.meta.role = 'runner'
  const { root, click, change } = controls(ctx)
  const calls = []
  ctx.api = async (_, { body }) => {
    calls.push(body)
    return { id: 'r', name: '商品查询', created: 10, passed: true, steps: [] }
  }
  await click('open', { kind: 'scene', id: 'scene' })
  assert.match(root.innerHTML, /data-au="run"/)
  change('enabled', '', false, '0')
  await click('remove', { index: '0' })
  assert.equal(ctx.automation.tabs[0].dirty, false)
  await click('run')
  await assert.rejects(() => runScenario(ctx, { ...ctx.project.scenarios[0], steps: ['get'] }))
  assert.deepEqual(calls, [{ scenario_id: 'scene', version: 7 }])
})

test('报告从第 1 次标记重复步骤并以纯文本显示跳过原因', async () => {
  const ctx = workspace()
  const common = { row: 0, step: 0, name: '商品查询', elapsed_ms: 2, state: 'pass', status: 200 }
  ctx.automation.reports = [{ id: 'r', created: 10, passed: true, name: '条件测试', steps: [
    { ...common, iteration: 0 }, { ...common, iteration: 1 },
    { ...common, state: 'skip', step: 1, status: 0, error: '条件 <sku> 未满足' }
  ] }]
  const { root, click } = controls(ctx)
  await click('open', { kind: 'report', id: 'r' })
  assert.match(root.innerHTML, /第 2 次/)
  assert.match(root.innerHTML, /条件 &lt;sku&gt; 未满足/)
  assert.match(root.innerHTML, /跳过 1/)
  assert.match(root.innerHTML, /请求合计 4 ms/)
  assert.doesNotMatch(root.innerHTML, /含等待/)
})

test('报告按微秒汇总请求，与包含等待的场景总耗时分别展示', async () => {
  const ctx = workspace()
  const common = { row: 0, name: '查询', elapsed_ms: 0, status: 200, state: 'pass' }
  ctx.automation.reports = [{ id: 'r', created: 10, passed: true, name: '等待', duration_us: 201470, steps: [
    { ...common, step: 0, elapsed_us: 680 }, { ...common, step: 1, elapsed_us: 730 }
  ] }]
  const { root, click } = controls(ctx)
  await click('open', { kind: 'report', id: 'r' })
  assert.match(root.innerHTML, /HTTP 200 · 680 μs/)
  assert.match(root.innerHTML, /请求合计 1\.41 ms/)
  assert.match(root.innerHTML, /总耗时（含等待） 201\.47 ms/)
})

test('旧报告中不足一毫秒的实际响应使用上界，跳过的步骤不计入请求', async () => {
  const ctx = workspace()
  const common = { row: 0, name: '查询', elapsed_ms: 0, elapsed_us: null, status: 200, state: 'pass' }
  ctx.automation.reports = [{ id: 'r', created: 10, passed: true, name: '旧场景', steps: [
    { ...common, step: 0 }, { ...common, step: 1 }, { ...common, step: 2, state: 'skip', status: 0 }
  ] }]
  const { root, click } = controls(ctx)
  await click('open', { kind: 'report', id: 'r' })
  assert.match(root.innerHTML, /HTTP 200 · &lt; 1 ms/)
  assert.match(root.innerHTML, /请求合计 &lt; 2 ms/)
  assert.doesNotMatch(root.innerHTML, /含等待|NaN|0 ms/)
})

function suiteWorkspace() {
  const ctx = workspace()
  const { scenarios } = ctx.project
  scenarios.push({ ...structuredClone(scenarios[0]), id: 'other', name: '第二场景' })
  ctx.project.suites = [{ id: 'all', name: '回归', scene_ids: ['scene', 'other'], stop_on_fail: false }]
  const calls = []
  ctx.save = async project => {
    ctx.project = project
    ctx.meta.version++
  }
  ctx.api = async (_, { body }) => {
    calls.push(body)
    const { scenario_id: id } = body
    const passed = id === 'scene'
    return {
      id: 'report-' + id, name: id, created: 10, scene_id: id, passed,
      steps: [{ row: 0, step: 0, name: '查询', state: passed ? 'pass' : 'fail', status: 200, elapsed_ms: 3 }]
    }
  }
  return { ctx, calls, ...controls(ctx) }
}

test('套件合计已执行场景的服务端耗时，旧版缺值时不显示部分合计', async () => {
  for (const complete of [true, false]) {
    const { ctx, root, click } = suiteWorkspace()
    const api = ctx.api
    ctx.api = async (...args) => {
      const result = await api(...args)
      if (complete || result.passed) result.duration_us = result.passed ? 4500 : 10400
      return result
    }
    await click('open', { kind: 'suite', id: 'all' })
    await click('run')
    assert.match(root.innerHTML, /请求合计 6 ms/)
    assert.match(root.innerHTML, /通过 · 4\.5 ms/)
    assert.equal(ctx.automation.reports[0].duration_us, complete ? 14900 : undefined)
    if (complete) assert.match(root.innerHTML, /场景合计（含等待） 14\.9 ms/)
    else assert.doesNotMatch(root.innerHTML, /场景合计/)
  }
})

test('通过全局搜索定位场景、数据和套件，重复打开保留原有草稿', () => {
  const { ctx, input } = suiteWorkspace()
  for (const query of ['场景用例 商品查询', '测试数据 商品编号', '测试套件 回归']) {
    const [{ kind, id }] = searchProject(ctx.project, query)
    assert.equal(openAutomation(ctx, kind, id), true)
    assert.equal(ctx.automation.id, id)
  }
  input('name', '未保存的修改')
  assert.equal(openAutomation(ctx, 'scene', 'scene'), true)
  assert.equal(openAutomation(ctx, 'suite', 'all'), true)
  assert.equal(openAutomation(ctx, 'request', 'get'), false)
  assert.equal(openAutomation(ctx, 'suite', 'deleted'), false)
  assert.equal(ctx.automation.id, 'all')
  assert.equal(ctx.automation.tabs.length, 3)
  assert.equal(ctx.automation.tabs.at(-1).draft.name, '未保存的修改')
})

test('套件名称去除两侧空格后不能与其他套件重名', async () => {
  const { ctx, click, input, notices } = suiteWorkspace()
  await click('new-suite')
  input('name', ' 回归 ')
  await click('save')
  assert.match(notices.at(-1).text, /名称已存在/)
  assert.equal(ctx.meta.version, 7)
  assert.equal(ctx.automation.tabs[0].dirty, true)
})

test('已保存套件和套件草稿都能阻止删除其引用的场景', async t => {
  const previous = globalThis.confirm
  globalThis.confirm = () => true
  t.after(() => {
    if (previous === undefined) delete globalThis.confirm
    else globalThis.confirm = previous
  })
  for (const draft of [false, true]) {
    const { ctx, click, notices } = suiteWorkspace()
    if (draft) {
      ctx.project.suites = []
      await click('new-suite')
      await click('add', { id: 'scene' })
    }
    await click('open', { kind: 'scene', id: 'scene' })
    await click('delete')
    assert.match(notices.at(-1).text, /套件使用此场景/)
    assert.equal(ctx.meta.version, 7)
    assert.equal(ctx.project.scenarios.length, 2)
  }
})

test('新建套件去除重复引用，重排保存后按同一项目版本执行并汇总场景结果', async () => {
  const { ctx, calls, click, input, change } = suiteWorkspace()
  await click('new-suite')
  input('name', '按序检查')
  change('stop', '', false)
  await click('add', { id: 'scene' })
  await click('add', { id: 'other' })
  await click('add', { id: 'other' })
  await click('up', { index: '1' })
  await click('run')
  const suite = ctx.project.suites.at(-1)
  assert.equal(suite.name, '按序检查')
  assert.deepEqual(suite.scene_ids, ['other', 'scene'])
  assert.deepEqual(calls, [{ scenario_id: 'other', version: 8 }, { scenario_id: 'scene', version: 8 }])
  const report = ctx.automation.reports[0]
  assert.equal(report.passed, false)
  assert.deepEqual(report.steps.map(step => step.scene_id), ['other', 'scene'])
})

test('套件启用失败即停时不发送后续场景', async () => {
  const { ctx, calls, click, change } = suiteWorkspace()
  await click('open', { kind: 'suite', id: 'all' })
  await click('down', { index: '0' })
  change('stop', '', true)
  await click('run')
  assert.equal(ctx.project.suites[0].stop_on_fail, true)
  assert.deepEqual(calls, [{ scenario_id: 'other', version: 8 }])
  assert.equal(ctx.automation.reports[0].passed, false)
})

test('执行者可在当前场景后停止已保存的套件，保留已完成的明细', async () => {
  const { ctx, calls, click, root } = suiteWorkspace()
  ctx.meta.role = 'runner'
  ctx.readonly = true
  const send = ctx.api
  ctx.api = async (...args) => {
    await click('stop-suite')
    return send(...args)
  }
  await click('open', { kind: 'suite', id: 'all' })
  assert.doesNotMatch(root.innerHTML, /data-au="(?:delete|save|add|up|down)"/)
  await click('run')
  assert.deepEqual(calls, [{ scenario_id: 'scene', version: 7 }])
  const [report] = ctx.automation.reports
  assert.equal(report.passed, false)
  assert.equal(report.steps[0].state, 'pass')
  assert.equal(report.steps[0].scene_id, 'scene')
})

test('整套场景在首次发送前检查引用、未保存的场景和累计执行上限', async () => {
  for (const reason of ['missing', 'dirty', 'count']) {
    const { ctx, calls, click, input, notices } = suiteWorkspace()
    if (reason === 'missing') ctx.project.scenarios.pop()
    if (reason === 'dirty') {
      await click('open', { kind: 'scene', id: 'other' })
      input('name', '未保存的场景名')
    }
    if (reason === 'count') ctx.project.scenarios[1].options = [{ repeat: 99 }]
    await click('open', { kind: 'suite', id: 'all' })
    await click('run')
    assert.deepEqual(calls, [], reason)
    assert.equal(notices.at(-1).kind, 'error', reason)
  }
})

test('套件运行中切换项目或版本变化不会启动下一场景', async () => {
  for (const reason of ['project', 'version']) {
    const { ctx, calls, click } = suiteWorkspace()
    const send = ctx.api
    ctx.api = async (...args) => {
      const report = await send(...args)
      if (reason === 'project') ctx.isCurrent = () => false
      else ctx.meta.version++
      return report
    }
    await click('open', { kind: 'suite', id: 'all' })
    await click('run')
    assert.deepEqual(calls, [{ scenario_id: 'scene', version: 7 }], reason)
  }
})

test('场景改名或改变排序不改变套件、接口和数据集的关联，重新加载后仍指向相同资源', async () => {
  const { ctx, click, input, change, calls, root } = suiteWorkspace()
  ctx.project.scenarios[1].name = '商品查询'
  await click('open', { kind: 'scene', id: 'scene' })
  input('name', '重命名后的场景')
  change('source', 'table')
  change('op', 'exists', false, '1')
  input('variable', 'sku', '1')
  await click('save')
  const original = ctx.project.scenarios.find(item => item.id === 'scene')
  assert.equal(original.name, '重命名后的场景')
  assert.equal(original.dataset_id, 'table')
  assert.equal(original.options[1].variable, 'sku')
  assert.deepEqual(original.steps, ['get', 'get'])
  assert.deepEqual(ctx.project.suites[0].scene_ids, ['scene', 'other'])
  const project = JSON.parse(JSON.stringify(ctx.project))
  project.scenarios.reverse()
  ctx.project = project
  await click('open', { kind: 'suite', id: 'all' })
  assert.match(root.innerHTML, /重命名后的场景/)
  input('name', '完整回归')
  await click('run')
  assert.equal(ctx.project.suites[0].id, 'all')
  assert.deepEqual(ctx.project.suites[0].scene_ids, ['scene', 'other'])
  assert.deepEqual(calls, [{ scenario_id: 'scene', version: 9 }, { scenario_id: 'other', version: 9 }])
  assert.equal(ctx.automation.reports[0].suite_id, 'all')
  assert.match(root.innerHTML, /data-kind="suite" data-id="all">[^]*查看套件/)
})

test('编排页预估每次手动运行的请求上限，切换数据来源后立即重算', async () => {
  const { ctx, root, input, click, change } = suiteWorkspace()
  ctx.project.scenarios[0].options = [{ repeat: 3 }, { disabled: true }]
  ctx.project.scenarios[1].data = [{ sku: 'A' }, { sku: 'B' }]
  await click('open', { kind: 'suite', id: 'all' })
  assert.match(root.innerHTML, /最多发送 7 次请求/)
  await click('open', { kind: 'scene', id: 'scene' })
  assert.match(root.innerHTML, /最多发送 3 次请求/)
  await click('data')
  input('text', 'sku\nA\nB\nC')
  await click('steps')
  assert.match(root.innerHTML, /最多发送 9 次请求/)
  await click('data')
  change('source', 'table')
  await click('steps')
  assert.match(root.innerHTML, /最多发送 3 次请求/)
  await click('data')
  change('source', '')
  await click('steps')
  assert.match(root.innerHTML, /最多发送 9 次请求/)
})

test('只读成员无法修改和运行套件，执行者也不能运行带有未保存变更的套件', async () => {
  for (const role of ['viewer', 'runner']) {
    const { ctx, click, input, change, calls, root } = suiteWorkspace()
    await click('open', { kind: 'suite', id: 'all' })
    if (role === 'runner') input('name', '尚未保存')
    ctx.readonly = true
    ctx.meta.role = role
    ctx.canRun = role === 'runner'
    ctx.redraw()
    assert.doesNotMatch(root.innerHTML, /data-au="(?:save|delete|remove|pick|new-suite|duplicate)"/)
    if (role === 'viewer') assert.doesNotMatch(root.innerHTML, /data-au="run"/)
    else assert.match(root.innerHTML, /data-au="run" disabled/)
    await click('down', { index: '0' })
    change('stop', '', true)
    await click('save')
    await click('run')
    assert.deepEqual(ctx.automation.tabs[0].draft.scene_ids, ['scene', 'other'])
    assert.equal(ctx.automation.tabs[0].draft.stop_on_fail, false)
    assert.equal(ctx.meta.version, 7)
    assert.deepEqual(calls, [])
  }
})

test('组合执行条件承接原值、支持组内且和组间或，随步骤移动且不覆盖已保存对象', async () => {
  const { ctx, click, input, change, root, notices } = suiteWorkspace()
  const first = { variable: 'sku', op: 'contains', expected: ' <sku> ' }
  ctx.project.scenarios[0].options = [{ ...first, repeat: 2 }]
  await click('open', { kind: 'scene', id: 'scene' })
  await click('settings', { index: '0' })
  change('op', 'groups', false, '0')
  const [tab] = ctx.automation.tabs
  const option = tab.draft.options[0]
  assert.deepEqual(option, { op: 'groups', variable: '', expected: '', groups: [[first]], repeat: 2 })
  assert.match(root.innerHTML, /&lt;sku&gt;/)
  await click('add-term', { index: '0', group: '0' })
  await click('add-group', { index: '0' })
  assert.doesNotMatch(root.innerHTML, /切回单条件/)
  await click('ungroup', { index: '0' })
  await click('save')
  assert.match(notices.at(-1).text, /第 1 组第 2 条/)
  assert.equal(ctx.meta.version, 7)
  const extra = { group: '0', term: '1' }
  const other = { group: '1', term: '0' }
  change('op', 'exists', false, '0', extra)
  input('variable', 'flag', '0', extra)
  input('variable', 'qty', '0', other)
  input('expected', '3', '0', other)
  await click('down', { index: '0' })
  assert.equal(tab.settings, 1)
  assert.match(root.innerHTML, /2 组条件/)
  assert.deepEqual(ctx.project.scenarios[0].options[0], { ...first, repeat: 2 })
  await click('save')
  assert.deepEqual(ctx.project.scenarios[0].options[1].groups, [
    [first, { variable: 'flag', op: 'exists', expected: '' }],
    [{ variable: 'qty', op: 'eq', expected: '3' }],
  ])
  await click('delete-term', { index: '1', ...extra })
  await click('delete-group', { index: '1', group: '1' })
  assert.match(root.innerHTML, /切回单条件/)
  await click('ungroup', { index: '1' })
  assert.deepEqual(tab.draft.options[1], { ...first, repeat: 2 })
  assert.equal(ctx.project.scenarios[0].options[1].groups.length, 2)
})

test('组合执行条件必须与服务端边界一致，拒绝混用、空条件和脱敏比较值', () => {
  const { project } = workspace()
  const term = { variable: 'sku', op: 'eq', expected: 'A' }
  const groups = Array(8).fill(Array(8).fill(term))
  const check = option => validateRun(project, { ...project.scenarios[0], options: [option] })
  assert.equal(check({ op: 'groups', groups }), 2)
  for (const invalid of [
    undefined, null, [], [[]], [...groups, [term]], [Array(9).fill(term)], [[null]],
    [[{ ...term, op: '' }]], [[{ ...term, op: 'groups' }]], [[{ ...term, variable: '{{sku}}' }]],
    [[term], [{ ...term, expected: '{{__APIKIT_PRIVATE__}}' }]],
  ]) assert.throws(() => check({ op: 'groups', groups: invalid }))
  assert.throws(() => check({ op: 'groups', variable: 'sku', groups }))
  assert.throws(() => check({ op: 'groups', expected: 'A', groups }))
  assert.throws(() => check({ ...term, groups }))
  assert.throws(() => check({ groups }))
})

test('组合条件只读时不提供增删或切换，执行者执行保存版本', async () => {
  const { ctx, root, click, change, calls } = suiteWorkspace()
  ctx.readonly = true
  ctx.meta.role = 'runner'
  ctx.project.scenarios[0].options = [{ op: 'groups', groups: [[{ variable: 'sku', op: 'exists' }]] }]
  await click('open', { kind: 'scene', id: 'scene' })
  await click('settings', { index: '0' })
  assert.match(root.innerHTML, /满足任一条件组/)
  assert.doesNotMatch(root.innerHTML, /data-au="(?:add-group|add-term|delete-group|delete-term|ungroup)"/)
  await click('add-group', { index: '0' })
  change('op', 'eq', false, '0', { group: '0', term: '0' })
  await click('run')
  assert.deepEqual(calls, [{ scenario_id: 'scene', version: 7 }])
})

test('拖动按落点上下半区精确插入，取消、原位和忙碌时不产生变更，键盘可逐步排序', async () => {
  const { ctx, root, click } = suiteWorkspace()
  const scene = ctx.project.scenarios[0]
  scene.steps.push('get')
  scene.options = [{ repeat: 1 }, { repeat: 2 }, { repeat: 3 }]
  await click('open', { kind: 'scene', id: 'scene' })
  const [tab] = ctx.automation.tabs
  const row = step => ({
    dataset: { step }, getBoundingClientRect: () => ({ top: 0, height: 60 }),
    removeAttribute(name) { delete this.dataset[name.slice(5)] },
  })
  const source = row('0'), target = row('2')
  const start = {
    target: { closest: () => ({ closest: () => source }) },
    dataTransfer: { setData() {} }, preventDefault() {},
  }
  const event = { target: { closest: () => target }, clientY: 20, preventDefault() {} }
  root.ondragstart(start)
  root.ondragover(event)
  assert.equal(target.dataset.drop, 'before')
  root.ondragover({ ...event, clientY: 56 })
  assert.equal(target.dataset.drop, 'after')
  root.ondragend()
  assert.equal(target.dataset.drop, undefined)
  assert.equal(source.dataset.dragging, undefined)
  root.ondragstart(start)
  root.ondrop({ ...event, target: { closest: () => row('1') } })
  assert.equal(tab.dirty, false)
  root.ondragstart(start)
  tab.busy = 'run'
  root.ondrop(event)
  assert.equal(tab.dirty, false)
  tab.busy = null
  root.ondragstart(start)
  root.ondrop(event)
  assert.deepEqual(tab.draft.options.map(o => o.repeat), [2, 1, 3])
  root.onkeydown({ ...start, altKey: true, key: 'ArrowDown' })
  assert.deepEqual(tab.draft.options.map(o => o.repeat), [1, 2, 3])
})


function delayedSuite() {
  const controls = suiteWorkspace()
  const { ctx, calls } = controls
  const { scenarios, suites } = ctx.project
  for (const id of ['third', 'fourth', 'fifth']) {
    scenarios.push({ ...structuredClone(scenarios[0]), id, name: id })
    suites[0].scene_ids.push(id)
  }
  const jobs = []
  ctx.api = (_, { body }) => new Promise((resolve, reject) => {
    calls.push(body)
    jobs.push({
      finish(passed = true) {
        resolve({ passed, duration_us: 3400, steps: [{ state: passed ? 'pass' : 'fail', row: 0, step: 0 }] })
      },
      fail() { reject(Error('中断')) },
    })
  })
  return { ...controls, jobs }
}

const flushJobs = () => new Promise(resolve => setImmediate(resolve))

test('手选并发只影响本次派发，按固定项目版本执行且乱序完成不影响报告顺序', async () => {
  const { ctx, calls, jobs, click, change, root } = delayedSuite()
  ctx.readonly = true
  ctx.meta.role = 'runner'
  await click('open', { kind: 'suite', id: 'all' })
  const [tab] = ctx.automation.tabs
  change('parallel', '2')
  assert.equal(tab.dirty, false)
  const pending = click('run')
  assert.equal(jobs.length, 2)
  assert.match(root.innerHTML, /停止派发/)
  change('parallel', '4')
  assert.equal(tab.parallel, 2)
  for (const index of [1, 2, 3, 4]) {
    jobs[index].finish(index !== 1)
    await flushJobs()
    assert.equal(jobs.length, Math.min(index + 2, 5))
  }
  assert.equal(ctx.automation.reports.length, 0)
  jobs[0].finish()
  await pending
  const ids = ctx.project.suites[0].scene_ids
  assert.deepEqual(calls, ids.map(scenario_id => ({ scenario_id, version: 7 })))
  assert.equal(tab.parallel, 1)
  assert.equal('parallel' in tab.draft, false)
  assert.equal('parallel' in ctx.project.suites[0], false)
  const [report] = ctx.automation.reports
  assert.equal(report.passed, false)
  assert.equal(report.parallel, 2)
  assert.ok(report.wall_us > 0)
  assert.equal(report.duration_us, 17000)
  assert.deepEqual(report.steps.map(s => s.scene_id), ids)
  assert.deepEqual(report.scenes.map(s => s.state), ['pass', 'fail', 'pass', 'pass', 'pass'])
  assert.match(root.innerHTML, /并发上限 2 · 网页计时/)
})

test('套件在失败、停止、连接中断及版本更替时停止派发，保留已返回和在途结果', async () => {
  for (const reason of ['assertion', 'stop', 'error', 'version', 'project']) {
    const { ctx, calls, jobs, click, change } = delayedSuite()
    ctx.project.suites[0].stop_on_fail = reason === 'assertion'
    await click('open', { kind: 'suite', id: 'all' })
    change('parallel', '3')
    const pending = click('run')
    assert.equal(jobs.length, 3)
    if (reason === 'stop') await click('stop-suite')
    if (reason === 'version') ctx.meta.version++
    if (reason === 'project') ctx.isCurrent = () => false
    if (reason === 'error') jobs[1].fail()
    else jobs[1].finish(reason !== 'assertion')
    await flushJobs()
    assert.equal(ctx.automation.reports.length, 0)
    assert.equal(jobs.length, 3)
    jobs[2].finish()
    jobs[0].finish()
    await pending
    assert.equal(calls.length, 3, reason)
    if (reason === 'project') {
      assert.equal(ctx.automation.reports.length, 0)
      continue
    }
    const [report] = ctx.automation.reports
    assert.equal(report.passed, false)
    assert.ok(report.reason)
    assert.equal(report.steps.length, reason === 'error' ? 2 : 3)
    assert.deepEqual(report.scenes.slice(2).map(s => s.state), ['pass', 'skip', 'skip'])
  }
})

test('套件未选择或并发数越界时串行执行，运行中编辑待派发场景不会覆盖草稿', async () => {
  for (const width of [undefined, '5', '2.5', '4']) {
    const { ctx, jobs, click, change, input } = delayedSuite()
    await click('open', { kind: 'suite', id: 'all' })
    if (width) change('parallel', width)
    const pending = click('run')
    assert.equal(jobs.length, width === '4' ? 4 : 1)
    await click('open', { kind: 'scene', id: width === '4' ? 'fifth' : 'other' })
    input('name', '正在修改')
    for (const job of jobs) job.finish()
    await pending
    assert.equal(ctx.automation.kind, 'scene')
    assert.equal(ctx.automation.tabs[1].draft.name, '正在修改')
    assert.equal(ctx.automation.tabs[1].dirty, true)
    assert.match(ctx.automation.reports[0].reason, /请先保存/)
    assert.equal(jobs.length, width === '4' ? 4 : 1)
  }
})

test('IF / ELSE 可在同一区段配对，邻接、跨界、重叠和半填循环在保存与执行前被拒绝', () => {
  const { project } = workspace()
  const scene = project.scenarios[0]
  const cond = { op: 'groups', groups: [[{ variable: 'sku', op: 'exists' }]] }
  const paired = { ...cond, loop_steps: 2, loop_count: 3 }
  const otherwise = { op: 'else' }
  const single = { loop_steps: 1, loop_count: 2 }
  for (const options of [
    [otherwise], [{}, otherwise], [cond, { ...otherwise, expected: 'x' }], [cond, { ...otherwise, variable: 'x' }],
    [cond, { ...otherwise, ...single }], [{ ...cond, ...single }, otherwise], [paired, single],
    [{ ...paired, loop_steps: 3 }], [{ loop_steps: 1 }], [{ loop_count: 2 }], [{ loop_steps: 1.5, loop_count: 2 }],
    [{ ...paired, loop_count: 101 }], [{ ...paired, loop_count: 1 }], [{ ...single, loop_count: '' }],
    [cond, { ...otherwise, groups: cond.groups }], [{ op: 'groups', groups: [[otherwise]] }]
  ]) {
    scene.options = options
    assert.throws(() => validateRun(project, scene), JSON.stringify(options))
  }
  for (const [options, calls] of [
    [[paired, otherwise], 6], [[cond, otherwise], 2], [[{ loop_count: 0, loop_steps: 0 }], 2],
    [[single, single], 4], [[{ ...paired, disabled: true }, otherwise], 3]
  ]) {
    scene.options = options
    assert.equal(validateRun(project, scene), calls)
  }
})

test('循环预算包含行数、每轮单步重复和等待，位置预算包含停用步骤和套件中的所有场景', async () => {
  const { ctx, calls, click, notices } = suiteWorkspace()
  const scene = ctx.project.scenarios[0]
  scene.data = [{ sku: 'A' }, { sku: 'B' }]
  scene.options = [{ loop_steps: 2, loop_count: 25, disabled: true }, { repeat: 2, delay_ms: 899 }]
  assert.equal(validateRun(ctx.project, scene), 100)
  ctx.project.requests[0].wait_ms = 1
  assert.throws(() => validateRun(ctx.project, scene), /90 秒/)
  scene.options[1].repeat++
  assert.throws(() => validateRun(ctx.project, scene), /150 步/)
  scene.options[1].repeat = 1
  scene.options[0].loop_count++
  assert.throws(() => validateRun(ctx.project, scene), /展开后的步骤数/)
  scene.options[0].loop_count--
  await click('open', { kind: 'suite', id: 'all' })
  await click('run')
  assert.deepEqual(calls, [])
  assert.match(notices.at(-1).text, /套件展开后的步骤数/)
})

test('步骤编排形成 IF / ELSE、扩展循环、从图定位并保存运行，移除循环保留原分支', async () => {
  const { ctx, calls, root, click, change, input, notices } = suiteWorkspace()
  const original = ctx.project.scenarios[0]
  original.steps.push('get')
  original.options = [{}, { op: 'eq', variable: 'old', expected: 'x' }]
  await click('open', { kind: 'scene', id: 'scene' })
  const [tab] = ctx.automation.tabs
  await click('settings', { index: '0' })
  change('op', 'eq', false, '0')
  input('variable', 'sku', '0')
  change('op', 'groups', false, '0')
  await click('settings', { index: '1' })
  change('op', 'else', false, '1')
  assert.deepEqual(tab.draft.options[1], { op: 'else', variable: '', expected: '' })
  assert.doesNotMatch(root.innerHTML, /data-field="variable"/)
  await click('settings', { index: '0' })
  change('loop', '', true, '0')
  assert.equal(tab.draft.options[0].loop_steps, 2)
  change('loop_steps', '1', false, '0')
  assert.equal(tab.draft.options[0].loop_steps, 2)
  change('loop_steps', '3', false, '0')
  input('loop_count', '', '0')
  await click('save')
  assert.equal(ctx.meta.version, 7)
  assert.match(notices.at(-1).text, /循环轮数/)
  input('loop_count', '4', '0')
  await click('graph')
  assert.match(root.innerHTML, /循环 4 轮/)
  assert.match(root.innerHTML, /ELSE · 否则/)
  assert.match(root.innerHTML, /最多发送 12 次请求/)
  await click('graph-step', { index: '2' })
  assert.match(root.innerHTML, /id="step-settings-2"/)
  assert.match(root.innerHTML, /最多发送 12 次请求/)
  assert.match(root.innerHTML, /第 1 至 3 步 · 4 轮/)
  assert.equal(root.innerHTML.match(/class="au-cycle" data-au="graph-step" data-index="0"/g).length, 3)
  assert.deepEqual(original.options[0], {})
  await click('run')
  assert.deepEqual(calls, [{ scenario_id: 'scene', version: 8 }])
  const [start, otherwise] = ctx.project.scenarios[0].options
  assert.deepEqual([start.op, start.loop_steps, start.loop_count, otherwise.op], ['groups', 3, 4, 'else'])
  await click('open', { kind: 'scene', id: 'scene' })
  change('loop', '', false, '0')
  assert.equal(tab.draft.options[0].loop_count, undefined)
  assert.equal(tab.draft.options[1].op, 'else')
})

test('循环首步可快速切换，停用 IF 会标明 ELSE 随之停用，跨循环的 ELSE 不可选', async () => {
  const { ctx, root, click, change, input } = suiteWorkspace()
  await click('open', { kind: 'scene', id: 'scene' })
  await click('settings', { index: '0' })
  change('loop', '', true, '0')
  change('op', 'exists', false, '0')
  input('variable', 'sku', '0')
  await click('settings', { index: '1' })
  assert.match(root.innerHTML, /option value="else" disabled/)
  await click('graph-step', { index: '0' })
  change('loop_steps', '2', false, '0')
  await click('settings', { index: '1' })
  assert.match(root.innerHTML, /option value="else">/)
  change('op', 'else', false, '1')
  change('enabled', '', false, '0')
  assert.match(root.innerHTML, /随 IF 停用 · ELSE/)
  change('enabled', '', true, '0')
  assert.doesNotMatch(root.innerHTML, /随 IF 停用/)
  change('op', 'groups', false, '1')
  assert.deepEqual(ctx.automation.tabs[0].draft.options[1].groups, [[{ op: 'eq', variable: '', expected: '' }]])
})

test('同一接口被多次引用时，拖动、键盘、重置、移除不会拆分循环或让 ELSE 关联另一 IF', async () => {
  const { ctx, root, click, change, notices } = suiteWorkspace()
  const scene = ctx.project.scenarios[0]
  const cond = { op: 'exists', variable: 'sku' }
  scene.steps.push('get', 'get')
  scene.options = [cond, { ...cond, variable: 'key', loop_steps: 3, loop_count: 2 }, { op: 'else' }, {}]
  await click('open', { kind: 'scene', id: 'scene' })
  const [tab] = ctx.automation.tabs
  await click('reset', { index: '1' })
  change('op', '', false, '1')
  await click('remove', { index: '1' })
  await click('up', { index: '2' })
  const row = step => ({ dataset: { step }, removeAttribute() {} })
  const start = { target: { closest: () => ({ closest: () => row('3') }) },
    dataTransfer: { setData() {} }, preventDefault() {} }
  root.ondragstart(start)
  root.ondrop({ target: { closest: () => row('0') }, preventDefault() {} })
  root.onkeydown({ ...start, altKey: true, key: 'ArrowUp' })
  await click('remove', { index: '3' })
  assert.equal(notices.length, 7)
  assert.equal(tab.dirty, false)
  assert.deepEqual(tab.draft, scene)
  change('loop', '', false, '1')
  await click('remove', { index: '1' })
  assert.equal(tab.draft.steps.length, 4)
  change('op', '', false, '2')
  await click('remove', { index: '1' })
  assert.equal(tab.draft.steps.length, 3)
})

test('流程图允许只读、执行者和运行中的用户定位，所有规则编辑路径均锁定', async () => {
  for (const role of ['viewer', 'runner', 'editor']) {
    const { ctx, root, click, input, change } = suiteWorkspace()
    ctx.readonly = role !== 'editor'
    ctx.meta.role = role
    const scene = ctx.project.scenarios[0]
    scene.options = [{ op: 'exists', variable: 'sku', loop_steps: 2, loop_count: 2 }, { op: 'else' }]
    await click('open', { kind: 'scene', id: 'scene' })
    const [tab] = ctx.automation.tabs
    if (!ctx.readonly) tab.busy = 'run'
    await click('graph')
    await click('graph-step', { index: '0' })
    assert.match(root.innerHTML, /data-field="loop_steps" data-index="0" disabled/)
    assert.match(root.innerHTML, /data-field="loop_count" value="2" data-index="0" disabled/)
    change('loop', '', false, '0')
    change('loop_steps', '1', false, '0')
    input('loop_count', '3', '0')
    change('op', '', false, '1')
    await click('reset', { index: '0' })
    await click('remove', { index: '0' })
    assert.equal(tab.dirty, false)
    assert.deepEqual(tab.draft, scene)
  }
})

test('报告按循环轮次区分单步重复和一次跳过，旧版未循环步骤不出现轮数', async () => {
  const ctx = workspace()
  const step = { row: 0, step: 0, name: '商品查询', elapsed_ms: 2, state: 'pass', status: 200 }
  ctx.automation.reports = [{ id: 'r', created: 10, passed: true, name: '条件测试', steps: [
    { ...step, cycle: 1 }, { ...step, cycle: 1, iteration: 1 },
    { ...step, cycle: 2, state: 'skip' }, { ...step, step: 1 }
  ] }]
  const { root, click } = controls(ctx)
  await click('open', { kind: 'report', id: 'r' })
  assert.match(root.innerHTML, /步骤 1 · 第 1 轮 · 第 2 次/)
  assert.match(root.innerHTML, /步骤 1 · 第 2 轮<\/small>/)
  assert.match(root.innerHTML, /步骤 2<\/small>/)
})
