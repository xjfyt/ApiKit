import assert from 'node:assert/strict';
import test from 'node:test';
import {
  beginCreate, createResource, mountLanding, removeResource, renderLanding, renderLibrary,
  renderResource, resourcePreview, updateResource,
} from '../library.js';

function workspace() {
  const project = {
    id: 'store', name: '样例商店', modules: [], folders: ['库存/调整'],
    requests: [
      { id: 'stock', name: '更新库存', method: 'PUT', url: 'https://example.invalid/stock',
        module_id: '', folder: '库存/调整', quick: false },
      { id: 'ping', name: '临时连通检查', method: 'GET', url: 'https://example.invalid/ping',
        module_id: '', folder: '', quick: true },
    ],
    documents: [{ id: 'doc', name: '使用 <指南>', module_id: '', body: '# 入门' }],
    models: { Inventory: { type: 'object' } }, model_modules: {},
  };
  return { project, readonly: false, library: {}, tab: null };
}

test('项目空态按桌面端顺序提供四类快捷入口和独立 cURL 按钮', () => {
  const ctx = workspace();
  const html = renderLanding(ctx);
  assert.deepEqual([...html.matchAll(/data-landing="(\w+)"/g)].map(match => match[1]),
    ['request', 'model', 'document', 'quick', 'curl']);
  assert.match(html, /新建 HTTP 接口.*新建数据模型.*新建 Markdown.*快捷请求.*导入 cURL/s);
  assert.doesNotMatch(html, /导入项目/);
  const requests = [];
  ctx.newRequest = draft => requests.push(draft);
  let click;
  mountLanding({ addEventListener(type, handler) { if (type === 'click') click = handler; } }, ctx);
  for (const landing of ['request', 'quick']) click({ target: { closest: () => ({ dataset: { landing } }) } });
  assert.deepEqual(requests, [
    { module_id: '', folder: '', quick: false },
    { module_id: '', folder: '', quick: true },
  ]);
});

test('只读项目展示引导，隐藏空态新建与导入操作，聚合文档复用安全预览', () => {
  const ctx = { ...workspace(), readonly: true, newRequest: () => assert.fail('只读成员不能新建请求') };
  const html = renderLanding(ctx);
  assert.match(html, /只读/);
  assert.doesNotMatch(html, /data-landing|新建|导入|<button/);
  mountLanding({ addEventListener: () => assert.fail('只读空态不挂载写操作') }, ctx);
  beginCreate(ctx, 'request');
  assert.match(resourcePreview('document', '# 预览\n<demo>'), /<h1>预览<\/h1>.*&lt;demo&gt;/s);
  assert.match(resourcePreview('model', '{"type":"object","properties":{"code":{"type":"number"}}}'), /<code>code<\/code>.*number/s);
});

test('在自定义模块建多级目录不会改变默认模块或原快照', () => {
  const { project } = workspace();
  const next = createResource(project, 'module', { name: '门店', description: '线下门店' });
  assert.ok(next.id);
  assert.deepEqual(project.modules, []);
  assert.equal(next.project.modules[0].id, next.id);
  assert.equal(next.project.modules[0].description, '线下门店');
  const folder = { name: '库存/调整', module_id: next.id };
  const result = createResource(next.project, 'folder', folder);
  assert.deepEqual(next.project.modules[0].folders, []);
  assert.ok(result.project.modules[0].folders.includes(folder.name));
  assert.deepEqual(result.project.folders, project.folders);
  assert.throws(() => createResource(result.project, 'folder', folder), /已存在/);
  assert.throws(() => createResource(result.project, 'folder', { ...folder, name: '订单//退款' }), /目录名/);
});

test('目录允许 32 级，超限时不写入截断路径', () => {
  const folder = { name: Array(32).fill('目录').join('/'), module_id: '' };
  const { project } = createResource(workspace().project, 'folder', folder);
  assert.ok(project.folders.includes(folder.name));
  const deepest = { ...folder, name: folder.name + '/末级' };
  assert.throws(() => createResource(project, 'folder', deepest), /32/);
  assert.ok(!project.folders.includes(deepest.name));
});

test('Markdown 文档保留原文，模型按名称保存解析后的 JSON 和归属模块', () => {
  const next = createResource(workspace().project, 'module', { name: '客户' });
  const input = { name: '客户资料', module_id: next.id, body: '# 示例\n\n姓名与编号' };
  const doc = createResource(next.project, 'document', input);
  assert.ok(doc.id);
  assert.deepEqual(doc.project.documents.at(-1), { ...input, id: doc.id });
  const model = { name: 'Customer', module_id: next.id, body: '{"type":"object","required":["id"]}' };
  const saved = createResource(doc.project, 'model', model);
  assert.equal(saved.id, model.name);
  assert.deepEqual(saved.project.models.Customer, JSON.parse(model.body));
  assert.equal(saved.project.model_modules.Customer, next.id);
  assert.deepEqual(doc.project.model_modules, {});
  assert.equal(doc.project.models.Customer, undefined);
  assert.throws(() => createResource(saved.project, 'model', { ...model, module_id: '' }), /同名/);
  assert.throws(() => createResource(saved.project, 'model', { ...model, name: 'Invalid', body: '{' }), /JSON/);
});

test('同名文档可分属不同模块，移动时拒绝覆盖或丢失归属', () => {
  const next = createResource(workspace().project, 'module', { name: '订单' });
  const original = next.project.documents[0];
  const doc = createResource(next.project, 'document', { ...original, module_id: next.id });
  const tab = { kind: 'document', id: original.id, draft: { ...original, module_id: next.id } };
  assert.throws(() => updateResource(doc.project, tab), /同名/);
  tab.draft.name = '下单指南';
  const changed = updateResource(doc.project, tab);
  assert.deepEqual(changed.documents.find(d => d.id === original.id), tab.draft);
  assert.equal(doc.project.documents[0].module_id, '');
  tab.draft.module_id = 'unknown';
  assert.throws(() => updateResource(doc.project, tab), /模块/);
});

test('模型字典保留与对象内建属性同名的条目和模块映射', () => {
  const next = createResource(workspace().project, 'module', { name: '仓储' });
  const model = { name: '__proto__', module_id: next.id, body: '{"type":"object"}' };
  const { project } = createResource(next.project, 'model', model);
  const restored = JSON.parse(JSON.stringify(project));
  assert.deepEqual(restored.models[model.name], { type: 'object' });
  assert.equal(restored.model_modules[model.name], next.id);
  assert.throws(() => createResource(project, 'model', model), /同名/);
});

test('与桌面端一致，模型可用布尔 Schema，字段和必填名单必须具有正确类型', () => {
  const { project } = workspace();
  const model = { name: 'Available', module_id: '', body: 'false' };
  assert.equal(createResource(project, 'model', model).project.models.Available, false);
  for (const value of [null, [], { properties: [] }, { required: 'id' }, { required: [0] }]) {
    const body = JSON.stringify(value);
    assert.throws(() => createResource(project, 'model', { ...model, body }), /根节点|properties|required/, body);
  }
});

test('模型仍被请求、草稿或其他模型引用时禁止改名，解除引用后可改名', () => {
  const { project } = workspace();
  const ref = { $ref: '#/components/schemas/Inventory' };
  const draft = { name: 'Stock', module_id: '', body: '{"type":"object"}' };
  const tab = { kind: 'model', id: 'Inventory', draft };
  project.models.Order = { properties: { items: { type: 'array', items: ref } } };
  assert.throws(() => updateResource(project, tab), /\$ref/);
  delete project.models.Order;
  const request = project.requests[0];
  request.schema = JSON.stringify(ref);
  assert.throws(() => updateResource(project, tab), /\$ref/);
  const pending = { kind: 'request', id: request.id, draft: { ...request } };
  delete request.schema;
  assert.throws(() => updateResource(project, tab, [pending]), /\$ref/);
  const changed = updateResource(project, tab);
  assert.deepEqual(changed.models, { Stock: { type: 'object' } });
  assert.deepEqual(project.models, { Inventory: { type: 'object' } });
});

test('请求体结构及打开的草稿保护转义模型名与嵌套引用，忽略同前缀模型', () => {
  const { project } = workspace();
  const id = 'A/B~C';
  project.models[id] = { type: 'object' };
  const model = { kind: 'model', id, draft: { name: 'Stock', body: '{}' } };
  const prefix = '#/components/schemas/A~1B~0C';
  const schema = ref => JSON.stringify({ properties: { rows: { type: 'array', items: { $ref: ref } } } });
  function assertReferenced(tabs) {
    assert.throws(() => updateResource(project, model, tabs), /\$ref/);
    assert.throws(() => removeResource(project, model, tabs), /\$ref/);
  }
  const request = project.requests[0];
  request.request_schema = schema(prefix + '/properties/id');
  assertReferenced([]);
  request.request_schema = schema(prefix).replace('$ref', '\\u0024ref');
  assertReferenced([]);
  request.request_schema = schema(prefix + 'Extra');
  assertReferenced([{ kind: 'request', draft: { ...request, request_schema: schema(prefix) } }]);
  assert.deepEqual(updateResource(project, model).models.Stock, {});
  assert.equal(Object.hasOwn(removeResource(project, model).models, id), false);
});

test('资源树分组展示目录、快捷请求、文档及未记录模块的旧数据模型', () => {
  const html = renderLibrary(workspace());
  for (const label of ['默认模块', '库存', '调整', '更新库存', '快捷请求', '临时连通检查', '数据模型', 'Inventory']) {
    assert.ok(html.includes(label), label);
  }
  assert.match(html, /使用 &lt;指南&gt;/);
  assert.doesNotMatch(html, /<指南>/);
});

test('按接口地址搜索时保留上级目录并排除无关请求', () => {
  const ctx = workspace();
  ctx.project.modules.push({ id: 'other', name: '配送', description: '', folders: [] });
  ctx.project.requests.push({
    id: 'delivery', name: '发货数量', method: 'GET', url: 'https://example.invalid/stock/delivery',
    module_id: 'other', folder: '出库', quick: false,
  });
  ctx.library.query = '/stock';
  const html = renderLibrary(ctx);
  assert.match(html, /库存/);
  assert.match(html, /调整/);
  assert.match(html, /更新库存/);
  assert.match(html, /配送/);
  assert.match(html, /出库/);
  assert.match(html, /发货数量/);
  assert.doesNotMatch(html, /临时连通检查/);
});

test('按方法、种类和关键词筛选，忽略查询值与请求头', () => {
  const ctx = workspace();
  const request = ctx.project.requests[0];
  request.url += '?region=sample-region';
  request.headers = [{ key: 'X-Store', value: 'sample-store' }];
  for (const query of ['sample-region', 'sample-store']) {
    ctx.library = { query };
    assert.doesNotMatch(renderLibrary(ctx), /更新库存/);
  }
  ctx.library = { query: '库存 put', filter: 'method:PUT' };
  assert.match(renderLibrary(ctx), /更新库存/);
  ctx.library = { query: '库存 put', filter: 'quick' };
  assert.doesNotMatch(renderLibrary(ctx), /更新库存/);
  ctx.library.query = '';
  assert.match(renderLibrary(ctx), /临时连通检查/);
});

test('文档和模型预览渲染标题和嵌套必填字段，名称与正文按文本转义', () => {
  for (const kind of ['document', 'model']) {
    const name = '示例 <item>';
    const item = { required: ['id'], properties: { id: { type: 'string', description: '<sample>' } } };
    const body = kind === 'document' ? '# 说明\n<sample>' : JSON.stringify({ type: 'array', items: item });
    const draft = { name, body, module_id: '' };
    const ctx = { ...workspace(), tab: { kind, id: name, draft } };
    const html = renderResource(ctx);
    assert.match(html, /&lt;item&gt;/);
    assert.doesNotMatch(html, /<item>|<sample>/);
    const preview = html.split('</textarea>').at(-1);
    assert.match(preview, /&lt;sample&gt;/);
    assert.match(preview, kind === 'document' ? /<h1>说明<\/h1>/ : /<code>id<\/code>.*必填.*string/s);
  }
});

test('只读用户可打开文档和模型，隐藏新建及保存入口', () => {
  const ctx = workspace();
  assert.match(renderLibrary(ctx), /data-create\b/);
  assert.doesNotMatch(renderLibrary({ ...ctx, readonly: true }), /data-create\b/);
  for (const kind of ['document', 'model']) {
    const draft = kind === 'document' ? ctx.project.documents[0]
      : { name: 'Inventory', module_id: '', body: '{"type":"object"}' };
    ctx.tab = { kind, id: draft.id ?? draft.name, draft };
    assert.match(renderResource(ctx), /data-save-resource\b/);
    assert.equal(renderResource(ctx).includes('data-visual-model'), kind === 'model');
    const html = renderResource({ ...ctx, readonly: true });
    assert.doesNotMatch(html, /data-save-resource\b/);
    assert.doesNotMatch(html, /data-remove-resource\b|data-visual-model\b/);
    assert.match(html, /<textarea[^>]* readonly\b/);
    assert.match(html, /<select[^>]* disabled\b/);
    assert.match(html, kind === 'document' ? /入门/ : /Inventory/);
  }
});

test('自定义模块以 ID 重命名，非空模块和仍有草稿的模块拒绝删除', () => {
  const { project, id } = createResource(workspace().project, 'module', { name: '库存' });
  const module = { kind: 'module', id, draft: { name: '仓库', description: '调拨' } };
  const changed = updateResource(project, module);
  assert.equal(project.modules[0].name, '库存');
  assert.deepEqual(changed.modules, [{ id, name: '仓库', description: '调拨', folders: [] }]);
  assert.throws(() => removeResource(changed, module, [{ kind: 'request', draft: { module_id: id } }]), /草稿/);
  const { project: populated } = createResource(changed, 'document', { name: '交接', module_id: id });
  assert.throws(() => removeResource(populated, module), /资源/);
  assert.deepEqual(removeResource(changed, module).modules, []);
  assert.equal(changed.modules.length, 1);
  assert.throws(() => removeResource(project, { kind: 'module', id: '' }), /模块/);
});

test('目录删除检查模块内的请求、草稿和子目录，保留其他模块同名路径', () => {
  const { project } = workspace();
  const folder = { kind: 'folder', module_id: '', id: '库存/调整' };
  assert.throws(() => removeResource(project, folder), /移出/);
  project.modules.push({ id: 'east', folders: ['库存/调整'] });
  const east = { ...folder, module_id: 'east' };
  const draft = { module_id: 'east', folder: '库存/调整/申请' };
  assert.throws(() => removeResource(project, east, [{ kind: 'request', draft }]), /移出/);
  const changed = removeResource(project, east);
  assert.deepEqual(changed.folders, project.folders);
  assert.deepEqual(changed.modules[0].folders, []);
  assert.deepEqual(project.modules[0].folders, ['库存/调整']);
});

test('删除模型时保护局部 JSON 指针并清理模块映射，删除文档只影响给定 ID', () => {
  const { project } = workspace();
  project.models['A/B'] = {};
  project.model_modules['A/B'] = '';
  project.models.Other = { $ref: '#/components/schemas/A~1B/items' };
  const item = { kind: 'model', id: 'A/B' };
  assert.throws(() => removeResource(project, item), /\$ref/);
  project.models.Other.$ref = '#/components/schemas/A~1BC';
  const changed = removeResource(project, item);
  assert.equal(Object.hasOwn(changed.model_modules, 'A/B'), false);
  assert.equal(Object.hasOwn(changed.models, 'A/B'), false);
  assert.deepEqual(project.models['A/B'], {});
  assert.deepEqual(removeResource(changed, { kind: 'document', id: 'doc' }).documents, []);
  assert.equal(changed.documents.length, 1);
});

test('GraphQL 与 MCP HTTP 创建未发送的 POST 草稿，沿用模块及所在目录', () => {
  const ctx = workspace(), drafts = [];
  ctx.newRequest = draft => drafts.push(draft);
  for (const kind of ['graphql', 'mcp']) {
    beginCreate(ctx, kind, 'mod1', '商品');
    beginCreate({ ...ctx, readonly: true }, kind, 'mod1', '商品');
  }
  assert.equal(drafts.length, 2);
  for (const draft of drafts) {
    assert.equal(draft.method, 'POST');
    assert.equal(draft.url, '');
    assert.equal(draft.body_kind, 'json');
    assert.equal(draft.module_id, 'mod1');
    assert.equal(draft.folder, '商品');
  }
  assert.ok(JSON.parse(drafts[0].body).query);
  assert.equal(JSON.parse(drafts[1].body).method, 'initialize');
  assert.equal(ctx.project.requests.length, 2);
});
