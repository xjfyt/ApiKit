import test from 'node:test'
import assert from 'node:assert/strict'
import { renderAccess, mountAccess, renderRows, compareProjects, memberCandidates, changeAccess } from '../access.js'

function fixture(role = 'owner') {
  const calls = []
  return {
    calls, user: { id: 'self', admin: true, username: '本人' },
    meta: { role, id: 'cloud', name: '示例商店', version: 2 }, readonly: ['runner', 'viewer'].includes(role),
    project: { id: 'desktop', name: '示例商店', requests: [], documents: [], models: {}, scenarios: [] },
    async api(...args) { calls.push(args) },
    toast(message) { assert.fail(message) },
  }
}
const member = { id: 'other', username: '小张', role: 'viewer' }

test('站点管理员和项目所有者的权限互相独立', async () => {
  const ctx = fixture('viewer')
  assert.match(renderAccess(ctx, 'users'), /新建用户/)
  assert.doesNotMatch(renderAccess(ctx, 'members'), /添加成员/)
  await assert.rejects(changeAccess(ctx, 'members', 'role', member, { role: 'editor' }))
  ctx.meta.role = 'owner'
  ctx.user.admin = false
  assert.match(renderAccess(ctx, 'members'), /添加成员/)
  assert.doesNotMatch(renderAccess(ctx, 'users'), /新建用户/)
  await assert.rejects(changeAccess(ctx, 'users', 'toggle', member))
  ctx.meta = null
  ctx.user.admin = true
  assert.match(renderAccess(ctx, 'users'), /新建用户/)
  assert.doesNotMatch(renderAccess(ctx, 'members'), /添加成员/)
  assert.deepEqual(ctx.calls, [])
})

test('成员操作使用云端项目 ID，排除已加入和停用账号', async () => {
  const ctx = fixture()
  const owner = { id: 'self', role: 'owner' }
  const disabled = { id: 'disabled', disabled: true }
  const candidate = { id: member.id, username: member.username }
  assert.deepEqual(memberCandidates([owner, candidate, candidate, disabled], [owner]), [candidate])
  await assert.rejects(changeAccess(ctx, 'members', 'remove', owner))
  await assert.rejects(changeAccess(ctx, 'members', 'remove', candidate))
  await assert.rejects(changeAccess(ctx, 'members', 'add', disabled, { role: 'viewer' }))
  await assert.rejects(changeAccess(ctx, 'members', 'add', member, { role: 'runner' }))
  await assert.rejects(changeAccess(ctx, 'members', 'role', candidate, { role: 'editor' }))
  await assert.rejects(changeAccess(ctx, 'members', 'role', member, { role: 'owner' }))
  await changeAccess(ctx, 'members', 'add', candidate, { role: 'viewer' })
  await changeAccess(ctx, 'members', 'role', member, { role: 'editor' })
  await changeAccess(ctx, 'members', 'remove', member)
  const path = '/api/projects/cloud/members/other'
  assert.deepEqual(ctx.calls, [
    [path, { method: 'PUT', body: { create_role: 'viewer' } }],
    [path, { method: 'PUT', body: { role: 'editor' } }],
    [path, { method: 'DELETE', body: {} }],
  ])
})

test('维护者只能管理编辑者、执行者和查看者，只有所有者可任命维护者', async () => {
  const ctx = fixture('maintainer')
  ctx.user.admin = false
  const keeper = { id: 'a', username: '首席', role: 'maintainer' }
  const owner = { id: 'b', username: '负责人', role: 'owner' }
  const other = { ...member, role: 'runner' }
  const rows = renderRows(ctx, 'members', [keeper, owner, other], '', '', 0)
  assert.match(renderAccess(ctx, 'members'), /添加成员/)
  assert.match(rows, /执行者/)
  assert.match(rows, /修改角色 · 小张/)
  assert.doesNotMatch(rows, /修改角色 · 首席|移除 · 负责人/)
  await assert.rejects(changeAccess(ctx, 'members', 'role', keeper, { role: 'editor' }))
  await assert.rejects(changeAccess(ctx, 'members', 'remove', keeper))
  await assert.rejects(changeAccess(ctx, 'members', 'remove', owner))
  await assert.rejects(changeAccess(ctx, 'members', 'role', member, { role: 'maintainer' }))
  await changeAccess(ctx, 'members', 'role', member, { role: 'runner' })
  ctx.meta.role = 'owner'
  await changeAccess(ctx, 'members', 'role', other, { role: 'maintainer' })
  assert.deepEqual(ctx.calls.map(call => call[1].body.role), ['runner', 'maintainer'])
})

test('账号修改只提交单项变更，限制本人操作、SSO 密码和字节长度', async () => {
  const ctx = fixture()
  const password = '示例数据'.repeat(3)
  const fields = { username: '  新用户  ', password, repeat: password, role: 'user' }
  await assert.rejects(changeAccess(ctx, 'users', 'toggle', ctx.user))
  await assert.rejects(changeAccess(ctx, 'users', 'role', ctx.user, fields))
  await assert.rejects(changeAccess(ctx, 'users', 'password', { ...member, sso: true }, fields))
  await assert.rejects(changeAccess(ctx, 'users', 'add', null, { ...fields, repeat: '' }), /不一致/)
  await assert.rejects(changeAccess(ctx, 'users', 'add', null, { ...fields, password: '中'.repeat(90), repeat: '中'.repeat(90) }), /字节/)
  await changeAccess(ctx, 'users', 'add', null, fields)
  await changeAccess(ctx, 'users', 'role', member, { role: 'admin' })
  await changeAccess(ctx, 'users', 'toggle', member)
  await changeAccess(ctx, 'users', 'password', member, fields)
  assert.deepEqual(ctx.calls, [
    ['/api/users', { method: 'POST', body: { username: '新用户', password, admin: false } }],
    ['/api/users/other', { method: 'PUT', body: { admin: true } }],
    ['/api/users/other', { method: 'PUT', body: { disabled: true } }],
    ['/api/users/other', { method: 'PUT', body: { password } }],
  ])
})

test('账号表格转义用户输入，搜索和翻页保留原始行索引', () => {
  const ctx = fixture()
  const list = Array.from({ length: 30 }, (_, i) => ({ username: '成员' + i, id: 'u' + i }))
  list.push({ username: '"><b>内容</b>', sso: true, id: 'sso', disabled: true })
  const page = renderRows(ctx, 'users', list, '', '', 1)
  assert.doesNotMatch(page, /<b>内容/)
  assert.match(page, /&lt;b&gt;内容/)
  assert.match(page, /data-index="30"/)
  const filtered = renderRows(ctx, 'users', list, '内容', 'disabled', 0)
  assert.doesNotMatch(filtered, /重置密码|成员2/)
  assert.match(filtered, /SSO/)
  const own = renderRows(ctx, 'users', [ctx.user], '', '', 0)
  assert.doesNotMatch(own, /修改角色|停用/)
  assert.match(own, /修改密码/)
})

test('恢复预览按资源标识匹配，统计同名移动、修改、移除和新增', () => {
  const current = {
    requests: [{ id: 'a', name: '请求' }], models: { 商品: {} },
    documents: [{ id: 'b', name: '文档' }], revision: 4,
  }
  const selected = {
    requests: [{ id: 'a', name: '旧请求' }], models: { 商品: {} }, model_modules: { 商品: '子模块' },
    scenarios: [{ id: 'd', name: '测试' }], revision: 3,
  }
  assert.deepEqual(compareProjects(current, selected), [
    { kind: '文档', name: '文档', action: '移除' },
    { kind: '接口', name: '旧请求', action: '修改' },
    { kind: '数据模型', name: '商品', action: '修改' },
    { kind: '场景', name: '测试', action: '新增' },
  ])
  assert.deepEqual(compareProjects(current, { ...current, revision: 55 }), [])
})

test('已加载项目中补齐的空步骤设置不算改动，非空设置的顺序仍影响执行', () => {
  const scene = { id: 's1', name: '结算', steps: ['x', 'y'] }
  const snapshot = options => ({ scenarios: [{ ...scene, options }] })
  assert.deepEqual(compareProjects(snapshot([]), { scenarios: [scene] }), [])
  const options = [{ repeat: 2 }, { repeat: 4 }]
  assert.deepEqual(compareProjects(snapshot(options), snapshot([...options].reverse())), [
    { kind: '场景', name: '结算', action: '修改' },
  ])
})

// Keep focus and control state across input events without a browser.
function panelStub() {
  const search = { value: '' }
  const fields = {}
  const list = { querySelectorAll: () => [] }
  const diff = {
    list, fields, search, querySelectorAll: () => [],
    querySelector: key => ({ '.ac-resource-list': list, '.ac-fields': fields, input: search })[key],
    click(dataset) { this.onclick({ target: { closest: () => ({ dataset }) } }) },
  }
  const controls = new Map()
  const batch = {
    querySelector(key) {
      if (!controls.has(key)) controls.set(key, { focus() {} })
      return controls.get(key)
    },
    get list() { return this.querySelector('.ac-candidates').innerHTML },
    click(batch) { return this.onclick({ target: { closest: () => ({ dataset: { batch } }) } }) },
    check(i, checked = true) { this.onchange({ target: { dataset: { pick: String(i) }, checked } }) },
    search(value) { this.querySelector('[type=search]').oninput({ target: { value } }) },
  }
  const dialog = {
    diff, batch,
    showModal() { this.open = true },
    close() { this.open = false; this.onclose?.() },
    replaceChildren() { this.html = '' },
    set innerHTML(html) {
      if (this.form) this.form.isConnected = false
      this.error = {}
      this.form = { isConnected: true, querySelector: key => key === '[role=alert]' ? this.error : null, querySelectorAll: () => [] }
      this.html = html
    },
    querySelector(name) { return ({ form: this.form, '.ac-diff': diff, '.ac-batch': batch })[name] || {} },
    async submit() { await this.form.onsubmit({ preventDefault() {} }) },
  }
  const panel = {
    isConnected: true, dialog, results: {}, search: { value: '', focus() {} }, filter: { value: '' },
    roles: { querySelectorAll: () => [] }, status: { value: '' }, login: { value: '' }, reset: {},
    querySelector(name) {
      if (name === '.ac-panel') return this
      if (name === 'dialog') return dialog
      if (name === '.ac-results') return this.results
      if (name === '.ac-roles') return this.roles
      if (name === '[data-status]') return this.status
      if (name === '[data-login]') return this.login
      if (name === '[data-ac=reset]') return this.reset
      if (name === '[type=search]') return this.search
      if (name === '.ac-toolbar select') return this.filter
      return { value: '' }
    },
    async click(ac, index, role) {
      const button = { dataset: { ac, index, role } }
      await this.onclick({ target: { closest: () => button } })
    },
  }
  return panel
}

test('无成员管理权限时只读取项目成员列表，不请求站点用户目录', async () => {
  for (const role of ['editor', 'runner', 'viewer']) {
    const ctx = fixture(role)
    const panel = panelStub()
    ctx.api = async path => { ctx.calls.push(path); return { members: [member] } }
    await mountAccess(panel, ctx, 'members')
    await panel.click('add')
    assert.deepEqual(ctx.calls, ['/api/projects/cloud/members'])
  }
})

test('大目录直接翻页只访问可见的 25 行，筛选后仍保留原始行号', () => {
  const ctx = fixture()
  let reads = 0
  const rows = new Proxy({ length: 100_000 }, {
    get(target, key) {
      if (key === 'length') return target.length
      reads++
      return { id: key, username: '成员' + key }
    },
  })
  const page = renderRows(ctx, 'users', rows, '', '', 3999)
  assert.equal(reads, 25)
  assert.match(page, /成员99999/)
  assert.match(page, /4000 \/ 4000/)
  const users = Array.from({ length: 54 }, (_, i) => ({ id: 'u' + i, username: '组员' + i, sso: i % 2 }))
  const filtered = renderRows(ctx, 'users', users, '组员', 'user', 1, null, { login: 'sso' })
  assert.match(filtered, /data-index="51"/)
  assert.doesNotMatch(filtered, /data-index="52"/)
  assert.match(filtered, /共 27 项/)
})

test('人员目录按角色汇总，支持搜索、账号状态与登录方式组合及一键重置', async () => {
  for (const section of ['members', 'users']) {
    const ctx = fixture(), panel = panelStub()
    const rows = [
      { id: 'a', username: 'Kai', role: 'viewer', sso: true, disabled: true },
      { id: 'b', username: 'Kat', role: 'viewer' },
      { id: 'c', username: 'Kay', role: 'runner', admin: true, sso: true, disabled: true },
      { id: 'd', username: 'Tom', role: 'viewer', sso: true, disabled: true },
    ]
    ctx.api = async () => ({ [section]: rows })
    const html = renderAccess(ctx, section)
    assert.match(html, /角色权限/)
    assert.equal(html.includes('筛选登录方式'), section === 'users')
    await mountAccess(panel, ctx, section)
    assert.match(panel.roles.innerHTML, /全部<\/span><b>4/)
    assert.match(panel.roles.innerHTML, /(?:查看者|普通用户)<\/span><b>3/)
    await panel.click('role-filter', undefined, section === 'users' ? 'user' : 'viewer')
    panel.search.value = ' ka '
    panel.search.oninput()
    assert.match(panel.results.innerHTML, /Kat/)
    if (section === 'users') {
      panel.login.value = 'sso'
      panel.login.onchange()
      assert.doesNotMatch(panel.results.innerHTML, /Kat/)
    }
    panel.status.value = 'disabled'
    panel.status.onchange()
    assert.match(panel.results.innerHTML, /Kai/)
    assert.doesNotMatch(panel.results.innerHTML, /Kat|Tom|Kay/)
    assert.equal(panel.reset.hidden, false)
    await panel.click('reset')
    assert.equal(panel.reset.hidden, true)
    assert.match(panel.results.innerHTML, /Kay/)
  }
})

async function invitation(onPut, count = 3, role = 'maintainer') {
  const ctx = fixture(role), panel = panelStub()
  ctx.user.admin = false
  const users = Array.from({ length: count }, (_, i) => ({ id: 'u' + i, username: '同事' + i }))
  users[0].username = '<名字>'
  // Another maintainer added a member after we opened the panel.
  let reads = 0
  ctx.api = async (path, options) => {
    if (path === '/api/users') return { users: [ctx.user, member, { ...member, id: 'x', disabled: true }, ...users] }
    if (path === '/api/projects/cloud/members') return { members: ++reads === 1 ? [] : [member] }
    ctx.calls.push([path, options])
    await onPut(path, ctx)
  }
  await mountAccess(panel, ctx, 'members')
  await panel.click('add')
  return { ctx, panel, batch: panel.dialog.batch }
}

test('跨页选择账号，核对角色后逐人提交，只重试未完成项，不显示服务端原始错误', async () => {
  const { ctx, panel, batch } = await invitation((path, ctx) => {
    if (path.endsWith('/u1')) throw { status: 409 }
    if (ctx.calls.length === 3) throw { status: 503, message: '原始报错' }
  }, 27)
  assert.equal(panel.dialog.open, true)
  assert.match(batch.list, /&lt;名字&gt;/)
  assert.doesNotMatch(batch.list, /本人|小张|同事25|<名字>/)
  assert.doesNotMatch(batch.innerHTML, /value="maintainer"|value="owner"/)
  batch.click('page')
  assert.match(batch.list, /checked/)
  batch.click('clear')
  batch.check(0)
  batch.check(1)
  batch.click('next')
  assert.match(batch.list, /同事25/)
  batch.check(26)
  batch.search('同事26')
  assert.doesNotMatch(batch.list, /同事25/)
  assert.match(batch.list, /checked/)
  batch.onchange({ target: { name: 'role', value: 'runner' } })
  batch.click('review')
  batch.click('back')
  batch.search('')
  batch.onchange({ target: { name: 'only', checked: true } })
  assert.doesNotMatch(batch.list, /同事25/)
  batch.click('review')
  assert.match(batch.innerHTML, /示例商店.*执行者/)
  assert.match(batch.innerHTML, /确认添加 3 人/)
  assert.deepEqual(ctx.calls, [])
  await batch.click('confirm')
  assert.match(batch.list, /已添加/)
  assert.match(batch.list, /保留原角色/)
  assert.match(batch.list, /未确认成功/)
  assert.doesNotMatch(batch.list, /原始报错/)
  assert.match(batch.innerHTML, /重试未完成的 1 人/)
  batch.onchange({ target: { name: 'incomplete', checked: true } })
  assert.match(batch.list, /同事26/)
  assert.doesNotMatch(batch.list, /已添加|保留原角色/)
  await batch.click('retry')
  assert.deepEqual(ctx.calls, [0, 1, 26, 26].map(i => [
    '/api/projects/cloud/members/u' + i, { method: 'PUT', body: { create_role: 'runner' } },
  ]))
  assert.doesNotMatch(batch.innerHTML, /重试/)
  assert.match(batch.innerHTML, /已添加 2 人 · 已在项目中 1 人/)
  batch.click('close')
  assert.equal(panel.dialog.open, false)
})

test('停止添加保留已完成条目，重复确认不并发写入', async () => {
  const { ctx, batch } = await invitation(() => {})
  batch.click('page')
  batch.click('review')
  const run = batch.click('confirm')
  batch.click('confirm')
  batch.click('stop')
  await run
  assert.equal(ctx.calls.length, 1)
  assert.match(batch.innerHTML, /未完成 2 人/)
  await batch.click('retry')
  assert.deepEqual(ctx.calls.map(([path]) => path.slice(-2)), ['u0', 'u1', 'u2'])
})

test('旧服务端、权限变更或切换项目会停止批次，不会回退到覆盖角色的请求', async () => {
  for (const stop of [
    () => { throw { status: 422 } },
    () => { throw { status: 403 } },
    ctx => { ctx.meta.role = 'editor' },
    ctx => { ctx.meta.id = 'another' },
    ctx => { ctx.user = null },
  ]) {
    const { ctx, batch } = await invitation((_, ctx) => stop(ctx))
    batch.click('page')
    batch.click('review')
    await batch.click('confirm')
    assert.deepEqual(ctx.calls, [
      ['/api/projects/cloud/members/u0', { method: 'PUT', body: { create_role: 'viewer' } }],
    ])
  }
})

test('历史快照需二次确认才能恢复，查看者及云端有更新时禁用恢复', async () => {
  for (const [role, latest, canRestore] of [
    ['viewer', 2, false], ['runner', 2, false], ['owner', 3, false], ['editor', 2, true], ['maintainer', 2, true],
  ]) {
    const ctx = fixture(role)
    const panel = panelStub()
    const old = { ...ctx.project, name: '旧示例' }
    const versions = [latest, 1].map(version => ({ version, username: '示例', created_at: 1730000000 }))
    ctx.api = async path => {
      if (path === '/api/projects/cloud/versions') return { versions }
      assert.equal(path, '/api/projects/cloud/versions/1')
      return { id: 'cloud', version: 1, project: old }
    }
    ctx.restore = async project => ctx.calls.push(project)
    await mountAccess(panel, ctx, 'versions')
    await panel.click('preview', 1)
    const { dialog } = panel
    assert.match(dialog.html, /旧示例/)
    assert.equal(dialog.html.includes('恢复此版本'), canRestore)
    if (!canRestore) continue
    await dialog.submit()
    assert.match(dialog.html, /确认恢复/)
    assert.ok(dialog.open)
    assert.deepEqual(ctx.calls, [])
    await dialog.submit()
    assert.deepEqual(ctx.calls, [old])
    assert.equal(dialog.open, false)
  }
})

test('二次确认前基线版本发生变化时，保留弹窗并阻止提交过时快照', async () => {
  const ctx = fixture()
  const panel = panelStub()
  ctx.api = async path => path.endsWith('/versions')
    ? { versions: [{ version: 1, username: '示例', created_at: 1730000000 }] }
    : { id: 'cloud', version: 1, project: ctx.project }
  ctx.restore = async project => ctx.calls.push(project)
  await mountAccess(panel, ctx, 'versions')
  await panel.click('preview', 0)
  await panel.dialog.submit()
  ctx.meta.version = 3
  await panel.dialog.submit()
  assert.ok(panel.dialog.open)
  assert.match(panel.dialog.error.textContent, /项目已变更/)
  assert.deepEqual(ctx.calls, [])
})

function audit(id, action = 'project.update', extra = {}) {
  return { id, action, actor: '小宋', target: null, created: 1730000000 + id, version: null, role: null, ...extra }
}

test('站点与项目审计独立授权，无权角色不拉取也不展示审计记录', async () => {
  for (const [admin, role, section] of [
    [false, 'owner', 'siteAudit'], [true, 'maintainer', 'projectAudit'], [true, 'runner', 'projectAudit'],
  ]) {
    const ctx = fixture(role)
    ctx.user.admin = admin
    const panel = panelStub()
    const shell = renderAccess(ctx, section)
    assert.doesNotMatch(shell, /ac-panel/)
    await mountAccess(panel, ctx, section)
    assert.deepEqual(ctx.calls, [])
    assert.equal(renderRows(ctx, section, [audit(1)], '', '', 0), '')
  }
  const ctx = fixture()
  ctx.meta = null
  const panel = panelStub()
  ctx.api = async path => {
    assert.equal(path, '/api/admin/audit')
    return { events: [audit(1, 'pair.create', { actor: '<b>甲</b>', code: 'not-rendered' })] }
  }
  await mountAccess(panel, ctx, 'siteAudit')
  assert.match(panel.results.innerHTML, /生成配对码/)
  assert.match(panel.results.innerHTML, /&lt;b&gt;甲&lt;\/b&gt;/)
  assert.doesNotMatch(panel.results.innerHTML, /<b>甲|not-rendered|data-ac="inspect"/)
})

test('项目审计通过游标加载，筛选已加载记录并以正确版本预览，审计页不能直接恢复', async () => {
  const ctx = fixture()
  ctx.user.admin = false
  const panel = panelStub()
  const path = '/api/projects/cloud/audit'
  ctx.api = async url => {
    ctx.calls.push(url)
    if (url === path) return { events: Array.from({ length: 50 }, (_, i) => audit(60 - i)), next: 11 }
    if (url === path + '?before=11') return {
      events: [audit(10, 'member.role', { target: '阿若', role: 'runner' }),
        audit(9, 'execute.scenario', { version: 1 })], next: null,
    }
    return { id: 'cloud', version: 1, project: { ...ctx.project, name: '发布前' } }
  }
  await mountAccess(panel, ctx, 'projectAudit')
  assert.match(panel.results.innerHTML, /加载更早记录/)
  await panel.click('older')
  assert.match(panel.results.innerHTML, /修改角色[\s\S]+阿若[\s\S]+执行者/)
  assert.match(panel.results.innerHTML, /发起场景测试/)
  assert.doesNotMatch(panel.results.innerHTML, /加载更早记录/)
  await panel.click('prev')
  assert.doesNotMatch(panel.results.innerHTML, /阿若/)
  panel.search.value = '阿若'
  panel.search.oninput()
  assert.match(panel.results.innerHTML, /修改角色/)
  assert.doesNotMatch(panel.results.innerHTML, /发起场景测试/)
  panel.search.value = 'v1'
  panel.filter.value = 'execute'
  panel.filter.onchange()
  assert.match(panel.results.innerHTML, /data-ac="inspect" data-index="51"/)
  await panel.click('inspect', 51)
  assert.match(panel.dialog.html, /发布前/)
  assert.doesNotMatch(panel.dialog.html, /恢复此版本/)
  await panel.dialog.submit()
  assert.doesNotMatch(panel.dialog.html, /确认恢复/)
  assert.deepEqual(ctx.calls, [path, path + '?before=11', '/api/projects/cloud/versions/1'])
})

test('切换项目后不显示上一个项目尚在传输的审计记录，权限变化时清空已有结果', async () => {
  const ctx = fixture()
  const panel = panelStub()
  ctx.api = async () => ({ events: [audit(8)], next: 8 })
  const pending = mountAccess(panel, ctx, 'projectAudit')
  ctx.meta = { ...ctx.meta, id: 'second' }
  await pending
  assert.equal(panel.results.innerHTML, undefined)
  await mountAccess(panel, ctx, 'projectAudit')
  assert.match(panel.results.innerHTML, /小宋/)
  ctx.api = async () => { throw Object.assign(new Error('拒绝访问'), { status: 403 }) }
  await panel.click('older')
  assert.doesNotMatch(panel.results.innerHTML, /小宋/)
  assert.match(panel.results.innerHTML, /拒绝访问/)
})

test('差异按字段对照并可按旧名称、快捷请求、套件和变化类型筛选，字段和搜索框不触发恢复', async () => {
  const ctx = fixture()
  const panel = panelStub()
  ctx.project.requests.push({ id: 'abc', name: '新搜索', headers: [{ key: 'lang', value: '中文' }] })
  ctx.project.models = { 商品: { type: 'object', properties: {} } }
  const target = {
    ...ctx.project, models: { 商品: { properties: {}, type: 'object' } },
    requests: [{ id: 'abc', name: '旧搜索', headers: [{ key: 'lang', value: '<b>英文</b>' }] },
      { id: 'test', name: '查询', quick: true }],
    suites: [{ id: 'nightly', name: '回归', scene_ids: ['one'] }],
  }
  assert.deepEqual(compareProjects(ctx.project, target).map(change => change.kind), ['接口', '快捷请求', '测试套件'])
  ctx.api = async path => path.endsWith('/versions') ? { versions: [{ version: 1, username: '用户', created_at: 1730000000 }] }
    : { id: 'cloud', version: 1, project: target }
  await mountAccess(panel, ctx, 'versions')
  await panel.click('preview', 0)
  assert.match(panel.dialog.html, /当前 v2[\s\S]+所选 v1/)
  assert.match(panel.dialog.html, /请求头\[0\][\s\S]+中文[\s\S]+&lt;b&gt;英文/)
  assert.doesNotMatch(panel.dialog.html, /<b>英文/)
  const { diff } = panel.dialog
  let prevent = false
  diff.search.onkeydown({ key: 'Enter', preventDefault() { prevent = true } })
  assert.equal(prevent, true)
  diff.search.value = '新搜索'
  diff.search.oninput()
  assert.match(diff.list.innerHTML, /旧搜索/)
  assert.doesNotMatch(diff.list.innerHTML, /快捷请求/)
  diff.search.value = ''
  diff.click({ change: '新增' })
  assert.match(diff.list.innerHTML, /快捷请求[\s\S]*测试套件/)
  assert.doesNotMatch(diff.list.innerHTML, /旧搜索/)
  diff.click({ resource: '1' })
  assert.match(diff.fields.innerHTML, /回归[\s\S]+one/)
  diff.click({ change: '移除' })
  assert.match(diff.list.innerHTML, /暂无匹配/)
  assert.deepEqual(ctx.calls, [])
})
