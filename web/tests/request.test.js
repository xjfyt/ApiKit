import test from 'node:test';
import assert from 'node:assert/strict';
import { readQuery, writeQuery, formatJson, renderRequest, requestMarkdown, requestPreview } from '../request.js';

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
