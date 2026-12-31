import test from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { esc, markdown } from '../ui.js'
import { loginPage, context, layout } from '../app.js'
import { beginCreate } from '../library.js'
import {
  client, draftRequest, emptyProject, execute, findDraft, persist, searchProject, unsaved, withRequest, moveTab, trimTabs,
} from '../state.js'

const login = { user: { username: '示例', admin: true }, allowed_origins: [] }
function snapshot(role = 'owner') {
  return { version: 5, id: 'cloud-id', name: '示例', role, project: emptyProject('示例') }
}

test('新请求默认不校验响应，复制时保留请求和响应结构以及开关', () => {
  const fresh = draftRequest()
  assert.equal(fresh.request_schema, '')
  assert.equal(fresh.validate_response, false)
  const source = { request_schema: '{"type":"string"}', schema: '{"type":"number"}', validate_response: true }
  const copy = draftRequest(source)
  for (const [key, value] of Object.entries(source)) assert.equal(copy[key], value)
})

test('网页仅通过服务端 /api 路由发送 JSON，并带当前会话的 CSRF 标识', async () => {
  const requests = []
  const api = client({ csrf: 'synthetic' }, async (path, options) => {
    requests.push([path, options])
    return new Response('{"ok":true}')
  })
  await api('/api/me')
  await api('/api/projects/cloud-id', { method: 'PUT', body: { version: 1 } })
  await api('/api/logout', { method: 'POST' })
  await assert.rejects(api('https://example.invalid/anything'))
  await assert.rejects(api('/api/../other'))
  assert.equal(requests.length, 3)
  assert.equal(requests[0][1].headers['x-csrf-token'], undefined)
  const [, update] = requests[1]
  assert.equal(update.credentials, 'same-origin')
  assert.equal(update.redirect, 'error')
  assert.equal(update.headers['x-csrf-token'], 'synthetic')
  assert.deepEqual(JSON.parse(update.body), { version: 1 })
  assert.equal(requests[2][1].body, '{}')
})

test('待登录时允许返回 401，已登录会话失效时通知界面', async () => {
  let expired = 0
  const session = {}
  const api = client(session, async () => new Response('{"error":"请登录"}', { status: 401 }), () => { expired++ })
  await assert.rejects(api('/api/me'), { message: '请登录', status: 401 })
  assert.equal(expired, 0)
  session.user = login.user
  await assert.rejects(api('/api/me'), { status: 401 })
  assert.equal(expired, 1)
})

test('首次初始化隐藏单点登录，启用 SSO 后可直接打开 OIDC 授权入口', () => {
  const onboarding = loginPage({ bootstrap: true, sso: true })
  assert.match(onboarding, /name="confirm"/)
  assert.doesNotMatch(onboarding, /oidc|onload=|onclick=/)
  const login = loginPage({ bootstrap: false, sso: true })
  assert.match(login, /href="\/auth\/oidc\/start"/)
  assert.doesNotMatch(login, /name="confirm"|minlength="8"/)
  assert.doesNotMatch(loginPage({}), /oidc/)
})

test('无项目时保留创建与账号入口。普通成员不展示站点用户管理', () => {
  const c = context({ user: { username: '示例' } }, null)
  assert.match(layout(c), /新建项目/)
  assert.doesNotMatch(layout(c), /data-act="curl"/)
  c.page = 'appearance'
  assert.match(layout(c), /桌面配对/)
  assert.doesNotMatch(layout(c), /用户管理/)
})

test('各工作区使用同一导航，工作台不显示产品标志，用户文本按字面值显示', () => {
  const data = snapshot()
  data.name = '<b>项目</b>'
  const c = context(login, null, data)
  c.newRequest({ name: '<script>bad()</script>' })
  for (const page of ['api', 'automation', 'history', 'basic', 'members', 'versions', 'appearance', 'pairing', 'users']) {
    c.page = page
    const result = layout(c)
    assert.match(result, /class="rail"/)
    assert.match(result, /&lt;b&gt;项目&lt;\/b&gt;/)
    assert.doesNotMatch(result, /ApiKit|<script>| onclick=| onload=/)
  }
})

test('项目存储键与资源标识独立。草稿、新建请求和测试数据互不覆盖', () => {
  const data = snapshot()
  const c = context(login, null, data)
  c.newRequest({ url: 'https://api.example.invalid/items?q=demo', quick: true })
  assert.notEqual(c.cloudId, c.project.id)
  const first = c.tab
  const candidate = withRequest(c.project, first.draft)
  assert.equal(c.project.requests.length, 0)
  assert.equal(candidate.requests[0].name, 'https://api.example.invalid/items')
  c.newRequest(first.draft)
  assert.notEqual(c.request.id, first.id)
  assert.equal(c.tabs.length, 2)
  assert.equal(unsaved(c), true)
  c.tabs.length = 0
  c.automation.tabs = [{ dirty: true }]
  assert.equal(unsaved(c), true)
  c.automation.tabs[0].dirty = false
  assert.equal(unsaved(c), false)
})

test('保存请求写入所属模块目录，保留未编辑的元数据和查询状态', () => {
  const project = emptyProject('目录')
  project.modules.push({ id: 'items', name: '商品', folders: [] })
  const request = draftRequest({ folder: '库存', module_id: 'items', url: 'https://example.invalid/info' })
  request.query_state.notes.page = { 0: '页码' }
  const saved = withRequest(project, request)
  const next = withRequest(saved, { ...request, name: '详情' })
  assert.equal(next.requests.length, 1)
  assert.deepEqual(next.modules[0].folders, ['库存'])
  assert.deepEqual(next.folders, [])
  assert.deepEqual(next.requests[0].query_state, request.query_state)
  assert.throws(() => withRequest(project, { ...request, module_id: 'unknown' }))
})

test('模型和文档独立创建草稿；搜索不包含查询值、文档正文和模型示例', () => {
  const project = emptyProject('索引')
  project.models = { Item: { example: 'marker' } }
  project.documents = [{ id: 'doc', name: '商品文档', body: 'marker' }]
  project.requests.push(draftRequest({ name: '商品接口', url: 'https://example.invalid/?q=marker' }))
  const doc = findDraft(project, 'document', 'doc')
  doc.body = ''
  assert.equal(project.documents[0].body, 'marker')
  assert.equal(JSON.parse(findDraft(project, 'model', 'Item').body).example, 'marker')
  assert.equal(searchProject(project, 'marker').length, 0)
  assert.equal(searchProject(project, '商品').length, 2)
  assert.equal(findDraft(project, 'model', 'toString'), null)
})

test('版本冲突不重试和不覆盖草稿，成功后按服务端返回的版本替换', async () => {
  const updates = []
  const c = context(login, async (path, options) => {
    assert.equal(path, '/api/projects/cloud-id')
    updates.push(options.body.version)
    if (updates.length === 1) throw Object.assign(new Error('冲突'), { status: 409 })
    return { ...snapshot(), version: 6, name: '新版本' }
  }, snapshot())
  const project = emptyProject('本次变更')
  await assert.rejects(persist(c, project), { status: 409 })
  project.name = '下一次编辑'
  assert.equal(c.conflict.project.name, '本次变更')
  assert.equal(c.project.name, '示例')
  assert.equal(c.saving, false)
  assert.deepEqual(updates, [5])
  await persist(c, project)
  assert.equal(c.conflict, null)
  assert.equal(c.meta.version, 6)
})

test('并发保存不会覆盖先前提交。只读成员不能在网页发送调试请求或保存', async () => {
  let finish
  const c = context(login, () => new Promise(resolve => { finish = resolve }), snapshot())
  const pending = persist(c, c.project)
  await assert.rejects(persist(c, c.project), /正在同步/)
  finish(snapshot('viewer'))
  await pending
  await assert.rejects(persist(c, c.project), /仅可浏览/)
  c.newRequest()
  assert.equal(c.tabs.length, 0)
  await execute(c, null)
  assert.doesNotMatch(layout(c), /data-act="quick"|data-create="menu"/)
})

test('发送时固定版本和请求快照，切换标签后响应仍绑定原请求', async () => {
  let finish, sent
  const c = context(login, async (path, options) => {
    assert.equal(path, '/api/projects/cloud-id/execute')
    sent = options.body
    return new Promise(resolve => { finish = resolve })
  }, snapshot())
  c.newRequest({ url: 'https://example.invalid/first' })
  const first = c.tab
  const pending = execute(c, first)
  first.draft.url = 'https://example.invalid/changed'
  c.newRequest()
  finish({ status: 200, body: '合成响应' })
  await pending
  assert.equal(sent.version, 5)
  assert.equal(sent.request.url, 'https://example.invalid/first')
  assert.equal(c.response, null)
  assert.equal(first.response.body, '合成响应')
  assert.equal(c.history[0].request.url, first.sent.url)
})

test('取消等待不写入历史。未授权的线上来源返回可见错误', async () => {
  const c = context(login, (path, { signal }) => new Promise((_, reject) => {
    signal.addEventListener('abort', () => reject(new Error('cancelled')))
  }), snapshot())
  c.newRequest({ url: 'https://example.invalid/request' })
  const pending = execute(c, c.tab)
  c.cancel()
  await pending
  assert.equal(c.response.error, '已取消等待')
  assert.equal(c.history.length, 0)
  c.api = async () => { throw new Error('未配置来源') }
  await execute(c, c.tab)
  assert.match(layout(c), /未配置来源/)
})

test('Markdown 仅使用本地安全格式，禁用远程图像、HTML 和外链', () => {
  const output = markdown('# 标题\n\n**重点**\n\n- 条目\n\n<img src=x>\n![img](https://example.invalid)\n\n```\n<test>\n```')
  assert.match(output, /<h1>标题<\/h1>/)
  assert.match(output, /<strong>重点<\/strong>/)
  assert.match(output, /<ul><li>条目/)
  assert.match(output, /&lt;img src=x&gt;/)
  assert.doesNotMatch(output, /<img|<test>|href=/)
  assert.equal(esc('"\'&'), '&quot;&#39;&amp;')
  assert.match(markdown('a'.repeat(262145)), /md-raw/)
})

test('网页静态入口只加载同仓模块，无 CDN 或内联脚本', () => {
  const html = readFileSync(new URL('../index.html', import.meta.url), 'utf8')
  assert.match(html, /<script type="module" src="\/app.js"><\/script>/)
  assert.doesNotMatch(html, /https?:\/\/| onclick=| onload=/)
  for (const [, file] of html.matchAll(/(?:src|href)="\/([a-z.]+)"/g)) {
    assert.ok(readFileSync(new URL('../' + file, import.meta.url), 'utf8').length > 50)
  }
})

test('左侧轨道按桌面端顺序展示完整功能名称，只有全局设置固定在底部', () => {
  const c = context(login, null, snapshot())
  const rail = layout(c).match(/<nav class="rail".*?<\/nav>/s)[0]
  assert.deepEqual(Array.from(rail.matchAll(/<\/svg>([^<]+)<\/button>/g), m => m[1]),
    ['接口管理', '自动化测试', '项目文档', '请求历史', '项目设置', '全局设置'])
  assert.match(rail, /项目设置<\/button><div class="spacer"><\/div><button data-page="appearance"/)
  assert.match(layout(c), /id="landing"/)
})

function catalogContext(role = 'editor') {
  const data = snapshot(role)
  const p = data.project
  p.modules = [{ id: 'inventory', name: '商品' }]
  p.requests = [
    draftRequest({ name: '库存', module_id: 'inventory', method: 'PUT', url: 'https://example.invalid/items?q=private' }),
    draftRequest({ name: '临时接口', quick: true, url: 'https://example.invalid/temporary' }),
  ]
  p.documents = [{ id: 'guide', name: '指南', body: '# 指南\n\n**已保存的内容**' }]
  p.models = { Item: { type: 'object', properties: { id: { type: 'integer' } }, required: ['id'] } }
  p.model_modules = { Item: 'inventory' }
  const c = context(login, null, data)
  c.page = 'docs'
  return c
}

test('项目文档从已保存快照聚合三类内容，忽略快捷请求和编辑草稿', () => {
  const c = catalogContext()
  c.open('document', 'guide')
  c.tab.draft.body = '编辑页还有修改'
  c.dirty()
  c.page = 'docs'
  const html = layout(c)
  assert.match(html, /<strong>已保存的内容<\/strong>/)
  assert.match(html, /未保存的修改仍保留/)
  assert.match(html, /data-doc="request"/)
  assert.match(html, /data-doc="model"/)
  assert.doesNotMatch(html, /临时接口|编辑页还有修改/)
  c.open('document', 'guide')
  assert.equal(c.tab.draft.body, '编辑页还有修改')
  assert.equal(c.tabs.length, 1)
})

test('项目文档按模块和方法筛选正式接口，预览不渲染查询值', () => {
  const c = catalogContext()
  c.book.module = 'inventory'
  c.book.query = 'PUT items'
  const html = layout(c)
  assert.match(html, /调试接口/)
  assert.match(html, /<h1>库存<\/h1>/)
  assert.doesNotMatch(html, /private|指南|临时接口|data-doc="model"/)
  c.book.module = ''
  assert.match(layout(c), /没有匹配的文档/)
})

test('只读成员可查看数据模型的字段和原始 JSON，不能新建或修改', () => {
  const c = catalogContext('viewer')
  c.book.kind = 'model'
  c.book.id = 'Item'
  const html = layout(c)
  assert.match(html, /<h1>Item<\/h1>/)
  assert.match(html, /<em>必填<\/em>/)
  assert.match(html, /JSON Schema/)
  assert.match(html, /复制 Markdown/)
  assert.doesNotMatch(html, /data-book="new"|编辑模型|data-act="write"/)
})

test('审计分页仅允许本站已知 GET 路径和单个正整数游标', async () => {
  const urls = []
  const api = client({}, async path => {
    urls.push(path)
    return new Response('{"events":[]}')
  })
  for (const path of ['/api/projects/a-b_4/audit?before=5', '/api/admin/audit?before=101']) {
    await api(path)
    await assert.rejects(api(path, { method: 'POST' }), /无效的服务路径/)
  }
  for (const path of [
    '/api/users?before=1', '/api/projects/a-b/audit?before=0', '/api/projects/a-b/audit?before=12&other=x',
    '/api/projects/a/b/audit?before=12', '/api/admin/audit?before=-1', '/api/admin/audit?after=3',
  ]) await assert.rejects(api(path), /无效的服务路径/)
  assert.deepEqual(urls, ['/api/projects/a-b_4/audit?before=5', '/api/admin/audit?before=101'])
})

test('审计授权分属站点与项目，执行和写入权限随成员角色变化', () => {
  for (const [role, run, write] of [
    ['owner', true, true], ['maintainer', true, true], ['editor', true, true],
    ['runner', true, false], ['viewer', false, false], ['unknown', false, false],
  ]) {
    const c = context(login, null, snapshot(role))
    assert.equal(c.canRun, run)
    assert.equal(c.readonly, !write)
    c.page = 'basic'
    assert.equal(layout(c).includes('data-page="projectAudit"'), role === 'owner')
    assert.equal(layout(c).includes('data-act="curl"'), write)
    c.page = 'appearance'
    assert.match(layout(c), /data-page="siteAudit"/)
    c.page = 'siteAudit'
    assert.match(layout(c), /<h2>站点审计<\/h2>/)
  }
  const c = context({ user: { username: '所有者', admin: false } }, null, snapshot())
  c.page = 'projectAudit'
  assert.match(layout(c), /<h2>项目审计<\/h2>/)
  c.page = 'appearance'
  assert.doesNotMatch(layout(c), /data-page="siteAudit"|data-page="users"/)
  const noProject = context(login, null)
  noProject.page = 'siteAudit'
  assert.match(layout(noProject), /<h2>站点审计<\/h2>/)
  assert.equal(noProject.canRun, false)
})

test('执行者发送已保存的请求标识和基准版本，不发送草稿或另存历史', async () => {
  const calls = []
  const data = snapshot('runner')
  const req = draftRequest({ name: '目录', url: 'https://example.invalid/catalog' })
  data.project.requests.push(req)
  const c = context(login, async (path, options) => {
    calls.push([path, options.body])
    return { status: 200, body: 'ok' }
  }, data)
  c.newRequest()
  assert.equal(c.tabs.length, 0)
  c.open('request', req.id)
  c.tab.draft.url = 'https://example.invalid/changed'
  await execute(c, c.tab)
  assert.deepEqual(calls, [['/api/projects/cloud-id/execute', { version: 5, request_id: req.id }]])
  assert.equal(c.sent.url, req.url)
  assert.match(layout(c), /请求代码/)
  c.page = 'history'
  c.replay = c.active
  assert.doesNotMatch(layout(c), /作为新请求打开/)
  await assert.rejects(persist(c, c.project), /不能保存/)
  await assert.rejects(execute(c, { id: 'none', draft: req }), /仅可执行已保存/)
  assert.equal(calls.length, 1)
})

test('旧快照补齐套件与控制项，新快照保存与冲突副本保留步骤顺序', async () => {
  const data = snapshot()
  delete data.project.suites
  data.project.scenarios.push({ id: 's', name: '结算', steps: ['a', 'b'] })
  const c = context(login, async () => { throw Object.assign(new Error('冲突'), { status: 409 }) }, data)
  assert.deepEqual(c.project.suites, [])
  assert.deepEqual(c.project.scenarios[0].options, [])
  c.project.suites.push({ id: 'batch', name: '全量', scene_ids: ['s'] })
  c.project.scenarios[0].options = [{ repeat: 2 }, { delay_ms: 1000 }]
  const next = withRequest(c.project, draftRequest({ url: 'https://example.invalid/items' }))
  await assert.rejects(persist(c, next), { status: 409 })
  assert.deepEqual(c.conflict.project.suites, c.project.suites)
  assert.deepEqual(c.conflict.project.scenarios, c.project.scenarios)
})

test('协议菜单只创建本地草稿，默认选中正文且不自动发送', () => {
  const c = context(login, () => assert.fail('创建协议草稿不访问服务器'), snapshot())
  for (const kind of ['mcp', 'graphql']) {
    beginCreate(c, kind)
    assert.equal(c.editor.tab, 'body')
    assert.equal(c.tab.dirty, true)
    assert.equal(c.sent, null)
    assert.ok(layout(c).includes(`data-protocol="${kind}"`))
  }
  assert.equal(c.tabs.length, 2)
  assert.deepEqual(c.project.requests, [])
})

test('全局搜索可打开场景、套件或静态数据，不搜索变量值，已有草稿保持独立', () => {
  const data = snapshot()
  data.project.scenarios.push({ id: 's', name: '库存用例', steps: [], data: [], folder: '门店', options: [] })
  data.project.datasets.push({ id: 'd', name: '库存表', rows: [{ value: 'marker' }] })
  data.project.suites.push({ id: 'all', name: '库存套件', scene_ids: ['s'] })
  const c = context(login, null, data)
  const results = searchProject(c.project, '库存')
  assert.deepEqual(results.map(r => r.kind), ['scene', 'data', 'suite'])
  assert.equal(searchProject(c.project, 'marker').length, 0)
  for (const result of results) {
    c.open(result.kind, result.id)
    assert.equal(c.page, 'automation')
    assert.equal(c.automation.id, result.id)
    assert.match(layout(c), /class="au-body"/)
  }
  c.automation.tabs[0].draft.name = '修改中'
  c.open('scene', 's')
  assert.equal(c.automation.tabs.length, 3)
  assert.equal(c.automation.tabs[0].draft.name, '修改中')
  assert.equal(c.project.scenarios[0].name, '库存用例')
})

test('标签移动保持响应与编辑状态，批量关闭保留草稿和运行中的请求', () => {
  const c = context(login, null, snapshot())
  for (const name of ['一', '二', '三', '四', '五']) c.newRequest({ name })
  const [one, two, three, four, five] = c.tabs
  one.controller = new AbortController()
  three.dirty = true
  assert.equal(moveTab(c, two, 2), false)
  assert.equal(moveTab(c, three, 0), true)
  assert.equal(moveTab(c, one, c.tabs.length), true)
  assert.deepEqual(c.tabs, [three, two, four, five, one])
  assert.equal(c.active, five)
  assert.equal(trimTabs(c, four, true), 1)
  assert.deepEqual(c.tabs, [three, two, four, one])
  assert.equal(c.active, four)
  assert.equal(trimTabs(c, four, false), 2)
  assert.deepEqual(c.tabs, [three, four, one])
  assert.equal(one.controller.signal.aborted, false)
  assert.equal(moveTab(c, five, 0), false)
  assert.equal(trimTabs(c, five, false), 0)
})
