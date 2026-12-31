import test from 'node:test';
import assert from 'node:assert/strict';
import {
  readQuery, writeQuery, formatJson, renderRequest, requestMarkdown, requestPreview, mountRequest,
  protocolTemplate, protocolFields, protocolPatch, pathParameters,
} from '../request.js';

const request = url => ({ url, query_state: { disabled: [], notes: {} } });

test('修改单个参数保留裸标记、空值、重复项、原始编码和片段', () => {
  const req = request('{{baseUrl}}/a%2Fb?flag&x=&x=a+b&x=a%20b&%71=%2f#ref?q=1');
  const rows = readQuery(req);
  assert.deepEqual(rows.map(r => [r.key, r.value]), [
    ['flag', ''], ['x', ''], ['x', 'a b'], ['x', 'a b'], ['q', '/']
  ]);
  rows[1].value = '{{id}} &+中#';
  writeQuery(req, rows);
  assert.equal(req.url, '{{baseUrl}}/a%2Fb?flag&x={{id}}%20%26%2B%E4%B8%AD%23&x=a+b&x=a%20b&%71=%2f#ref?q=1');
});

test('越界禁用项排到末尾，不恢复为活动字段或文件字段', () => {
  const req = request('/?item=1');
  req.query_state.disabled.push([100_000, { key: 'file', value: '', enabled: true, file: true }]);
  const rows = readQuery(req);
  assert.equal(rows.length, 2);
  assert.equal(rows[1].enabled, false);
  assert.equal(rows[1].file, false);
  writeQuery(req, rows);
  assert.equal(req.url, '/?item=1');
});

test('禁用项只写入元数据，重复参数说明按启用顺序恢复', () => {
  const req = request('/search?tag=a&tag=b&tag=c');
  const rows = readQuery(req);
  rows[1].enabled = false;
  rows[1].description = '备用';
  rows[2].description = '次选';
  writeQuery(req, rows);
  assert.equal(req.url, '/search?tag=a&tag=c');
  assert.equal(req.query_state.notes.tag[1], '次选');
  assert.equal(req.query_state.disabled[0][0], 1);
  const restored = readQuery(JSON.parse(JSON.stringify(req)));
  assert.deepEqual(restored.map(r => [r.value, r.enabled, r.description]), [
    ['a', true, ''], ['b', false, '备用'], ['c', true, '次选']
  ]);
  restored[1].enabled = true;
  writeQuery(req, restored);
  assert.equal(req.url, '/search?tag=a&tag=b&tag=c');
  assert.equal(req.query_state.notes.tag[2], '次选');
});

test('参数名与原型属性同名也能保存和恢复说明', () => {
  const req = request('/?__proto__=a&constructor=b&toString=c');
  const rows = readQuery(req);
  for (const row of rows) row.description = row.value;
  writeQuery(req, rows);
  const restored = readQuery(JSON.parse(JSON.stringify(req)));
  assert.deepEqual(restored.map(r => r.description), ['a', 'b', 'c']);
  assert.equal(Object.hasOwn(Object.prototype, '0'), false);
});

test('格式化保留变量、重复键、大整数、转义和字符串中的空白', () => {
  const raw = String.raw`{"id":9007199254740993,"id":{{id}},"text":"a  b, \"c\" \u4E2D"}`;
  const pretty = formatJson(raw);
  assert.match(pretty, /\n/);
  assert.equal(pretty.replace(/"(?:\\.|[^"\\])*"|\s+/g, s => s.trim()), raw);
  assert.equal(formatJson(pretty), pretty);
});

test('格式化拒绝无效 JSON 和未闭合的变量', () => {
  for (const raw of ['{"id":}', '[1,]', '{"x":{{id}', '{"x":1 2}']) {
    assert.throws(() => formatJson(raw));
  }
});

function editor(extra, ui = {}) {
  return {
    project: { modules: [{ id: 'm', name: '商品', folders: ['目录'] }], models: { Item: {} } },
    request: { ...request('https://api.example.test/v1'), name: '商品详情', method: 'GET', ...extra },
    editor: ui, canRun: true, readonly: false,
  };
}

test('路径参数仅取路径并去重，最后启用的前置赋值优先，不显示变量值', () => {
  const pre = [
    { key: 'id', value: 'ignored', enabled: true },
    { key: ' id ', value: 'private-value', enabled: true, secret: true },
    { key: 'id', value: 'backup', enabled: false },
    { key: '未填', value: '{{__APIKIT_PRIVATE__}}', enabled: true },
    { key: 'lang', enabled: false },
  ];
  for (const prefix of ['https://{{host}}:{{port}}', '{{baseUrl}}', '']) {
    const url = prefix + '/{{ id }}/{{id}}-{{lang}}/{{未填}}/{{sku}}?id={{filter}}#{{fragment}}';
    const ctx = editor({ url, pre });
    const before = structuredClone(ctx.request);
    assert.deepEqual(pathParameters(ctx.request), [
      { key: 'id', index: 1, state: '已赋值' },
      { key: 'lang', index: 4, state: '已停用' },
      { key: '未填', index: 3, state: '待填写' },
      { key: 'sku', index: undefined, state: '待绑定' },
    ]);
    const html = renderRequest(ctx);
    assert.equal(html.match(/data-path=/g).length, 4);
    assert.doesNotMatch(html, /private-value|backup|ignored/);
    assert.match(html, /data-rq-tab="query" aria-pressed="true">Params<small>5/);
    assert.deepEqual(ctx.request, before);
  }
  for (const url of ['{{baseUrl}}', 'https://{{host}}?v={{k}}', '//{{host}}/{{id}}', '/{{}}/{{__APIKIT_PRIVATE__}}/{{no',
    '/{{' + '中'.repeat(86) + '}}']) assert.deepEqual(pathParameters({ url }), []);
  const ctx = editor({ url: '/{{<img src=x>}}' });
  ctx.readonly = true;
  assert.match(renderRequest(ctx), /data-path="0"[^>]*disabled/);
  assert.doesNotMatch(renderRequest(ctx), /<img/);
});

test('手动添加路径赋值仅预填停用行，定位已有行不修改项目、URL 或 Query', () => {
  const ctx = editor({ url: '/{{id}}/{{sku}}?q={{sku}}#one', pre: [{ key: 'id', enabled: true, value: '1' }] });
  const before = structuredClone(ctx.request);
  let edits = 0, focused, toast;
  ctx.dirty = () => edits++;
  ctx.toast = message => { toast = message; };
  const panel = { querySelector: selector => selector.startsWith('[data-index')
    ? { focus() { focused = selector; } } : null };
  const view = { querySelector: selector => selector === '.rq-panel' ? panel : null, querySelectorAll: () => [] };
  mountRequest({ querySelector: () => view }, ctx);
  const click = dataset => view.onclick({ target: { closest: () => ({ dataset }) } });
  click({ path: '0' });
  assert.equal(ctx.editor.tab, 'pre');
  assert.match(focused, /data-index="0"/);
  assert.equal(edits, 0);
  assert.deepEqual(ctx.request, before);
  click({ rqTab: 'query' });
  click({ path: '1' });
  assert.match(focused, /data-index="1"/);
  assert.match(toast, /勾选启用/);
  before.pre.push({ key: 'sku', enabled: false, value: '', file: false, secret: false, description: '' });
  assert.deepEqual(ctx.request, before);
  click({ rqTab: 'query' });
  click({ path: '1' });
  assert.equal(edits, 1);
  assert.deepEqual(ctx.request, before);
});

test('补全与响应结构编辑仅对相应的可编辑区域开放', () => {
  const ctx = editor({ body_kind: 'json' }, { tab: 'body' });
  assert.match(renderRequest(ctx), /data-complete/);
  ctx.request.body_kind = 'text';
  assert.doesNotMatch(renderRequest(ctx), /data-complete/);
  ctx.request.body_kind = 'json';
  ctx.editor.mode = 'design';
  assert.match(renderRequest(ctx), /data-visual/);
  ctx.readonly = true;
  assert.doesNotMatch(renderRequest(ctx), /data-visual/);
  ctx.editor.mode = 'debug';
  assert.doesNotMatch(renderRequest(ctx), /data-complete/);
});

test('修改地址后 Params 计数始终包含唯一的路径参数及所有查询行', () => {
  const ctx = editor({ url: '' });
  ctx.dirty = () => {};
  const badge = {};
  const panel = { querySelector: () => ({ dataset: { table: 'query' } }) };
  const view = { querySelector: key => key === '.rq-panel' ? panel
    : key === '[data-rq-tab="query"] small' ? badge : null };
  mountRequest({ querySelector: () => view }, ctx);
  function change(value) {
    view.oninput({ target: { dataset: { field: 'url' }, value, closest: () => null } });
  }
  change('/items/{{id}}/{{id}}?n=1&n=2');
  assert.equal(badge.textContent, 3);
  assert.match(panel.innerHTML, /data-path="0"/);
  change('/items/{{other}}');
  assert.equal(badge.textContent, 1);
  change('/items');
  assert.equal(badge.textContent, '');
  assert.doesNotMatch(panel.innerHTML, /data-path=/);
});

test('地址补全兼容输入法、键盘与鼠标，接受后走正常的 Query 更新且不触发发送', () => {
  const ctx = editor({
    url: '/items?name={{', pre: ['编号', '分类'].map(key => ({ key, value: 'synthetic', enabled: true })),
  });
  let menu, sent = 0, edits = 0;
  const events = {}, attrs = {};
  ctx.dirty = () => edits++;
  ctx.send = () => sent++;
  const url = {
    dataset: { field: 'url' }, value: ctx.request.url, closest: () => null, scrollLeft: 0,
    getBoundingClientRect: () => ({ bottom: 120, top: 90, left: 120, right: 680 }),
    setAttribute(name, value) { attrs[name] = value; },
    removeAttribute(name) { delete attrs[name]; },
    setRangeText(text, start, end) { this.value = this.value.slice(0, start) + text + this.value.slice(end); },
    setSelectionRange(start, end) { this.selectionStart = start; this.selectionEnd = end; },
    dispatchEvent() { view.oninput({ target: this }); },
  };
  url.setSelectionRange(url.value.length, url.value.length);
  const panel = { querySelector: () => ({ dataset: { table: 'query' } }) };
  const view = {
    querySelector: selector => selector === '.rq-panel' ? panel : selector === '[data-field=url]' ? url : null,
    addEventListener(type, fn) { events[type] = fn; },
    append(el) { menu = el; },
    ownerDocument: {
      defaultView: { innerWidth: 960, innerHeight: 640, getComputedStyle: () => ({ paddingLeft: 0 }) },
      createElement: tag => tag === 'canvas' ? { getContext: () => null } : {
        setAttribute() {}, remove() { menu = null; }, style: {}, offsetWidth: 300, offsetHeight: 80,
        set innerHTML(text) {
          assert.doesNotMatch(text, /synthetic/);
          this.children = Array.from(text.matchAll(/id="(rq-option-\d+)"/g), m => ({ id: m[1], setAttribute() {} }));
        },
      },
    },
  };
  mountRequest({ querySelector: () => view }, ctx);
  const key = (key, extra) => {
    const ev = { target: url, key, ...extra,
      preventDefault() { this.defaultPrevented = true; }, stopPropagation() { this.stopped = true; } };
    events.keydown(ev);
    if (!ev.stopped) url.onkeydown(ev);
    return !!ev.defaultPrevented;
  };
  events.compositionstart();
  view.oninput({ target: url, isComposing: true });
  assert.ok(!menu);
  assert.equal(key('Enter', { isComposing: true }), false);
  assert.equal(key('Enter'), false);
  assert.equal(sent, 0);
  events.compositionend({ target: url });
  assert.equal(menu.children.length, 2);
  assert.equal(key('ArrowDown'), true);
  assert.equal(attrs['aria-activedescendant'], 'rq-option-1');
  assert.equal(key('Enter'), true);
  assert.equal(sent, 0);
  assert.equal(edits, 2);
  assert.deepEqual(attrs, {});
  assert.equal(ctx.request.url, '/items?name={{分类}}');
  assert.match(panel.innerHTML, /value="{{分类}}"/);
  assert.equal(key(' ', { ctrlKey: true, code: 'Space' }), true);
  assert.equal(key('Escape'), true);
  assert.ok(!menu);
  view.oninput({ target: Object.assign(url, { value: '/items/{{' }) });
  assert.ok(!menu); // Stale offsets must not replace text.
  url.setSelectionRange(url.value.length, url.value.length);
  view.oninput({ target: url });
  menu.onclick({ target: { closest: () => ({ dataset: { choice: '0' } }) } });
  assert.equal(ctx.request.url, '/items/{{编号}}');
  assert.match(panel.innerHTML, /data-path="0"/);
  assert.equal(sent, 0);
  key('Enter');
  assert.equal(sent, 1);
});

test('调试、设计与文档预览使用同一份草稿，文档不输出真实参数值', () => {
  const ctx = editor({
    module_id: 'm', folder: '目录', url: 'https://api.example.test/v1?id=private-value',
    description: '**接口说明**', example: '</pre><img src=x>', schema: '{}',
  });
  const debug = renderRequest(ctx);
  assert.equal(debug.match(/data-rq-tab=/g).length, 8);
  assert.match(debug, /data-rq-tab="query" aria-pressed="true">Params<small>1/);
  ctx.editor.mode = 'design';
  const design = renderRequest(ctx);
  assert.match(design, /value="m" selected>商品/);
  assert.match(design, /value="目录" selected/);
  assert.match(design, /value="Item">Item/);
  assert.doesNotMatch(design, /<img/);
  ctx.editor.mode = 'doc';
  const preview = renderRequest(ctx);
  assert.match(preview, /<strong>接口说明<\/strong>/);
  assert.match(preview, /<dt>id<\/dt>/);
  assert.doesNotMatch(preview, /private-value|<img|data-send/);
});

test('只读成员可查看配置但不能发送、保存及编辑', () => {
  const ctx = editor({ name: '"><img src=x>' });
  ctx.canRun = false;
  ctx.readonly = true;
  const html = renderRequest(ctx);
  assert.match(html, /data-send[^>]*disabled/);
  assert.match(html, /data-save disabled/);
  assert.match(html, /data-field="url"[^>]*readonly/);
  assert.doesNotMatch(html, /<img|data-batch|data-remove/);
});

test('网页正文类型与服务端限制一致，文件模式仅展示限制', () => {
  const ctx = editor({ body_kind: 'binary', body: 'private-path' }, { tab: 'body' });
  const html = renderRequest(ctx);
  assert.doesNotMatch(html, /data-body="(?:multipart|binary)"|private-path/);
  assert.match(html, /无法读取本地文件/);
  assert.match(html, /data-body="form"/);
});

test('展示 JSON 提取和时间断言配置，避免不兼容操作符', () => {
  const rules = [
    { source: 'json', op: 'capture', path: '$.id', capture: 'orderId' },
    { source: 'time', op: 'lt', expected: '1000' },
  ];
  const html = renderRequest(editor({ rules }, { tab: 'rules' }));
  assert.match(html, /data-rule="capture" value="orderId"/);
  assert.match(html, /data-rule="expected" value="1000"/);
  assert.equal(html.match(/value="type"/g).length, 1);
});


test('项目阅读页与复制的 Markdown 只共享公开定义，响应样例隐藏私密字段', () => {
  const req = editor({
    url: 'https://api.example.test/items?name=private1&key=private2&access_token=private3#private4',
    headers: [
      { enabled: true, key: 'Accept', value: 'private5', description: 'JSON|XML\n格式' },
      { enabled: true, key: 'Authorization', value: 'private6' },
      { enabled: true, key: 'Hidden', value: 'private7', secret: true },
    ],
    cookies: [{ enabled: true, key: 'CookieName', value: 'private8' }],
    body: 'private9', auth_value: 'private10',
    example: '{"item":"苹果","access_token":"private11","x":{"pwd":"private12"},"x":null}',
    schema: '{"properties":{"password":{"type":"string","default":"private13"}}}',
  }).request;
  const html = requestPreview(req), md = requestMarkdown(req);
  for (const text of [html, md]) {
    assert.doesNotMatch(text, /private|Hidden|Authorization|CookieName|商品详情/);
    assert.match(text, /苹果/);
    assert.match(text, /string/);
    assert.match(text, /••••••/);
  }
  assert.doesNotMatch(html, /<h2>/);
  assert.match(md, /GET https:\/\/api\.example\.test\/items/);
  assert.match(md, /Query \| name/);
  assert.match(md, /Header \| Accept \| JSON\\\|XML 格式/);
  assert.match(req.example, /private11/);
});

test('文档省略含身份信息的地址与非结构化样例', () => {
  const req = editor({ url: 'https://private@api.example.test/path', example: 'private' }).request;
  for (const text of [requestPreview(req), requestMarkdown(req)]) {
    assert.doesNotMatch(text, /private/);
    assert.match(text, /已隐藏含身份信息的地址/);
    assert.match(text, /仅展示有效的 JSON 内容/);
  }
});

test('执行者可发送并停止已保存的请求，不能保存、编辑或导入', () => {
  const ctx = editor({ ...protocolTemplate('graphql'), url: 'https://example.test/query' }, { tab: 'body' });
  ctx.readonly = true;
  let sent = 0, stopped = 0;
  ctx.send = () => sent++;
  ctx.cancel = () => stopped++;
  const html = renderRequest(ctx);
  assert.match(html, /可执行/);
  assert.doesNotMatch(html, /data-send[^>]*disabled|data-protocol|data-format/);
  assert.match(html, /data-save disabled/);
  assert.match(html, /data-field="body"[^>]*readonly/);
  const url = {};
  const view = { querySelector: k => k === '[data-field=url]' ? url : null };
  mountRequest({ querySelector: () => view }, ctx);
  const click = action => view.onclick({ target: { closest: () => ({ dataset: { [action]: '' } }) } });
  assert.equal(url.onpaste, undefined);
  click('send');
  assert.equal(sent, 1);
  ctx.running = true;
  click('send');
  assert.equal(stopped, 1);
  ctx.running = false;
  ctx.canRun = false;
  click('send');
  click('save');
  click('protocol');
  assert.equal(sent, 1);
});

test('GraphQL 和 MCP HTTP 新建草稿无目标、无凭据，使用独立的 JSON 正文和请求头', () => {
  for (const kind of ['graphql', 'mcp']) {
    const req = protocolTemplate(kind);
    const before = structuredClone(req);
    assert.equal(req.url, '');
    assert.equal(req.method, 'POST');
    assert.equal(req.body_kind, 'json');
    const headers = Object.fromEntries(req.headers.map(row => [row.key, row.value]));
    assert.equal(headers['Content-Type'], 'application/json');
    assert.equal(headers.Accept, kind === 'mcp' ? 'application/json, text/event-stream'
      : 'application/graphql-response+json, application/json');
    assert.equal(req.headers.length, 2);
    assert.match(renderRequest(editor(req, { tab: 'body' })), /data-protocol/);
    const fields = protocolFields(req);
    assert.equal(fields.kind, kind);
    const patch = protocolPatch(req, fields);
    assert.deepEqual(JSON.parse(patch.body), JSON.parse(req.body));
    assert.deepEqual(req, before);
    req.headers[0].value = '';
    assert.deepEqual(protocolTemplate(kind), before);
  }
  assert.throws(() => protocolTemplate('other'));
});

test('GraphQL 编辑保留变量中的大整数、嵌套字段、转义和重复键，空操作名可省略', () => {
  const req = protocolTemplate('graphql');
  req.body = String.raw`{"variables":{"first":9007199254740993,"dup":"a","dup":"b","x":{"query":"\\n"}},"query":"query Price { product { name } }","operationName":"Price"}`;
  const fields = protocolFields(req);
  assert.equal(fields.operation, 'Price');
  assert.match(fields.raw, /9007199254740993/);
  assert.equal(fields.raw.match(/"dup"/g).length, 2);
  const changes = { ...fields, query: 'query Filter($sku:String!) {\n product(sku:$sku) { id }\n}', operation: 'Filter' };
  const next = protocolPatch(req, changes);
  const body = JSON.parse(next.body);
  assert.equal(body.query, changes.query);
  assert.equal(body.operationName, 'Filter');
  assert.match(next.body, /9007199254740993/);
  assert.equal(next.body.match(/"dup"/g).length, 2);
  assert.equal(protocolFields({ ...req, ...next }).raw, fields.raw);
  assert.ok(!('operationName' in JSON.parse(protocolPatch(req, { ...changes, operation: '' }).body)));
  for (const edit of [{ query: ' ' }, { operation: '1-X' }, { raw: '[]' }, { raw: '{"sku":' }]) {
    assert.throws(() => protocolPatch(req, { ...fields, ...edit }));
  }
});

test('扩展字段、重复顶级键或不完整的正文保留原始编辑方式', () => {
  const req = protocolTemplate('graphql');
  for (const body of ['{"query":"{ a }","extensions":{}}', '{"query":"{ a }","query":"{ b }"}',
    '{"jsonrpc":"2.0","method":"notifications/initialized","id":1}', '{"query":', '{}', '[]']) {
    const draft = { ...req, body };
    assert.equal(protocolFields(draft), undefined);
    const html = renderRequest(editor(draft, { tab: 'body' }));
    assert.doesNotMatch(html, /data-protocol/);
    assert.match(html, /data-field="body"/);
  }
});

test('MCP 初始化、通知和调用分别生成消息，保持版本头唯一并防止会话混入初始化', () => {
  const req = protocolTemplate('mcp');
  const fields = protocolFields(req);
  assert.equal(fields.method, 'initialize');
  assert.equal(fields.version, '2025-11-25');
  const notify = protocolPatch(req, { ...fields, method: 'notifications/initialized', version: '2025-06-18' });
  assert.deepEqual(JSON.parse(notify.body), { jsonrpc: '2.0', method: 'notifications/initialized' });
  assert.equal(notify.headers.find(row => row.key === 'MCP-Protocol-Version').value, '2025-06-18');
  const second = { ...req, ...notify };
  assert.equal(protocolFields(second).version, '2025-06-18');
  const call = { ...fields, method: 'tools/call', raw: '{"name":"example","arguments":{"n":1}}', rpcId: '"demo-2"' };
  const next = protocolPatch(second, call);
  assert.deepEqual(JSON.parse(next.body), { jsonrpc: '2.0', id: 'demo-2', method: 'tools/call', params: JSON.parse(call.raw) });
  assert.equal(next.headers.filter(row => row.key === 'MCP-Protocol-Version').length, 1);
  assert.equal(protocolFields({ ...req, ...next }).method, 'tools/call');
  for (const invalid of [{ rpcId: 'null' }, { rpcId: '1.5' }, { raw: '{}' }, { method: 'unknown' }, { version: 'bad' }]) {
    assert.throws(() => protocolPatch(req, { ...call, ...invalid }));
  }
  req.headers.push({ key: 'mcp-session-id', value: 'synthetic', enabled: true });
  assert.throws(() => protocolPatch(req, fields), /MCP-Session-Id/);
  assert.match(renderRequest(editor(req, { tab: 'headers' })), /type="password"[^>]*value="synthetic"/);
  assert.doesNotMatch(requestMarkdown(req), /mcp-session-id|synthetic/);
});

test('修改 MCP 地址后停用旧会话，保留其他请求头及停用的版本备注', () => {
  const req = protocolTemplate('mcp');
  req.url = 'https://example.test/mcp';
  const session = { key: 'MCP-Session-Id', value: 'synthetic', enabled: true };
  const disabled = { key: 'MCP-Protocol-Version', value: '2025-03-26', description: '兼容', enabled: false };
  req.headers.push(session, disabled);
  const ctx = editor(req, { tab: 'body' });
  let changes = 0, notice;
  ctx.toast = message => { notice = message; };
  ctx.dirty = () => changes++;
  const panel = { querySelector: () => null };
  const view = { querySelector: sel => sel === '.rq-panel' ? panel : null };
  mountRequest({ querySelector: () => view }, ctx);
  view.oninput({ target: { dataset: { field: 'url' }, value: 'https://example.test/v2/mcp', closest: () => null } });
  assert.equal(changes, 1);
  assert.match(notice, /停用/);
  assert.equal(session.enabled, false);
  assert.equal(req.headers[0].enabled, true);
  const patch = protocolPatch(req, { ...protocolFields(req), method: 'tools/list', raw: '{}', rpcId: '2' });
  assert.ok(patch.headers.includes(disabled));
  assert.equal(patch.headers.filter(row => row.enabled && row.key === 'MCP-Protocol-Version').length, 1);
});
