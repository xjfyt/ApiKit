import test from 'node:test'
import assert from 'node:assert/strict'
import { renderAccess, mountAccess, renderRows, compareProjects, memberCandidates, changeAccess } from '../access.js'

function fixture(role = 'owner') {
  const calls = []
  return {
    calls, user: { id: 'self', admin: true, username: '本人' },
    meta: { role, id: 'cloud', name: '示例商店', version: 2 }, readonly: role === 'viewer',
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

test('成员操作仅允许普通角色，使用云端项目 ID，排除已加入和停用账号', async () => {
  const ctx = fixture()
  const owner = { id: 'self', role: 'owner' }
  const disabled = { id: 'disabled', disabled: true }
  assert.deepEqual(memberCandidates([owner, member, disabled], [owner]), [member])
  await assert.rejects(changeAccess(ctx, 'members', 'remove', owner))
  await assert.rejects(changeAccess(ctx, 'members', 'add', disabled, { role: 'viewer' }))
  await assert.rejects(changeAccess(ctx, 'members', 'role', member, { role: 'owner' }))
  await changeAccess(ctx, 'members', 'add', member, { role: 'viewer' })
  await changeAccess(ctx, 'members', 'role', member, { role: 'editor' })
  await changeAccess(ctx, 'members', 'remove', member)
  const path = '/api/projects/cloud/members/other'
  assert.deepEqual(ctx.calls, [
    [path, { method: 'PUT', body: { role: 'viewer' } }],
    [path, { method: 'PUT', body: { role: 'editor' } }],
    [path, { method: 'DELETE', body: {} }],
  ])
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

// Limit the fake DOM to the controls used by the list and version dialogs.
function panelStub() {
  const dialog = {
    showModal() { this.open = true },
    close() { this.open = false },
    set innerHTML(html) {
      if (this.form) this.form.isConnected = false
      this.error = {}
      this.form = { isConnected: true, querySelector: key => key === '[role=alert]' ? this.error : null, querySelectorAll: () => [] }
      this.html = html
    },
    querySelector(name) { return name === 'form' ? this.form : {} },
    async submit() { await this.form.onsubmit({ preventDefault() {} }) },
  }
  const panel = {
    isConnected: true, dialog,
    querySelector(name) {
      if (name === '.ac-panel') return this
      if (name === 'dialog') return dialog
      return { value: '' }
    },
    async click(ac, index) {
      const button = { dataset: { ac, index } }
      await this.onclick({ target: { closest: () => button } })
    },
  }
  return panel
}

test('非所有者只读取本项目成员列表，不请求站点用户目录', async () => {
  for (const role of ['editor', 'viewer']) {
    const ctx = fixture(role)
    const panel = panelStub()
    ctx.api = async path => { ctx.calls.push(path); return { members: [member] } }
    await mountAccess(panel, ctx, 'members')
    await panel.click('add')
    assert.deepEqual(ctx.calls, ['/api/projects/cloud/members'])
  }
})

test('历史快照需二次确认才能恢复，查看者及云端有更新时禁用恢复', async () => {
  for (const [role, latest, canRestore] of [['viewer', 2, false], ['owner', 3, false], ['editor', 2, true]]) {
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
