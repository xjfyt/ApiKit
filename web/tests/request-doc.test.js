import { test } from 'node:test';
import assert from 'node:assert/strict';
import { contractDocument, modelName, privateField } from '../contract-doc.js';

const hidesExample = (req, project) => contractDocument(req, project).hideExample;
const ref = name => ({ $ref: '#/components/schemas/' + name });
const both = (doc, check) => { check(doc.html); check(doc.markdown); };

test('模型名只接受单段本地引用，并按 JSON Pointer 顺序解码斜杠和波浪号', () => {
  assert.equal(modelName(ref('价格~1元~0~01').$ref), '价格/元~~1');
  for (const invalid of [undefined, null, 7, '', '#/other', ref('').$ref, ref(' ').$ref,
    ref('name/type').$ref, ref('a~2').$ref, ref('x~').$ref, ref('x\n').$ref, ref('名'.repeat(683)).$ref]) {
    assert.equal(modelName(invalid), null);
  }
});

test('按 OpenAPI nullable 和 JSON Schema 类型数组展示可空类型，省略枚举值', () => {
  const req = {
    request_schema: JSON.stringify({ type: 'integer', nullable: true, description: '数量' }),
    schema: JSON.stringify({ properties: {
      color: { enum: ['red', 'blue'] }, length: { type: ['number', 'null'], nullable: true },
    } }),
  };
  both(contractDocument(req), text => {
    assert.match(text, /根节点/);
    assert.match(text, /数量/);
    assert.match(text, /integer \\?\| null/);
    assert.match(text, /number \\?\| null/);
    assert.match(text, /enum/);
    assert.doesNotMatch(text, /null \\?\| null|\bred\b|\bblue\b/);
  });
});

test('文档展开同一项目内的请求、响应模型，保留必填关系并实时读取草稿', () => {
  const item = {
    type: 'object', required: ['sku'], properties: {
      sku: { type: 'string', description: '商品编号', default: 'never-copy' },
      size: { type: ['number', 'null'], examples: [98765] },
    },
  };
  const project = { models: { '商品/明细': item, 列表: { type: 'array', items: ref('商品~1明细') } } };
  const req = {
    request_schema: JSON.stringify({ type: 'object', properties: { items: ref('列表') } }),
    schema: JSON.stringify(ref('商品~1明细')), validate_response: true,
    example: 'never-copy', body: 'secret-body',
  };
  const copy = structuredClone({ req, project });
  const result = contractDocument(req, project);
  assert.equal(hidesExample(req, project), false);
  assert.deepEqual({ req, project }, copy);
  both(result, text => {
    assert.match(text, /请求结构/);
    assert.match(text, /响应结构/);
    assert.match(text, /商品\/明细/);
    assert.match(text, /发送后校验/);
    assert.doesNotMatch(text, /never-copy|98765|secret-body/);
  });
  assert.match(result.html, /<code>items\[\]\.sku<\/code>.*<strong>是<\/strong>.*商品编号/);
  assert.ok(result.markdown.includes('| items\\[\\].sku | string | 是 | 商品编号 |'));
  assert.ok(result.markdown.includes('| size | number \\| null | 否 | — |'));
  req.request_schema = JSON.stringify({ properties: { customer: { type: 'string' } } });
  item.properties.sku.description = '编号已修改';
  const edited = contractDocument(req, project);
  both(edited, text => {
    assert.match(text, /customer/);
    assert.match(text, /编号已修改/);
    assert.doesNotMatch(text, /items|商品编号/);
  });
});

test('按名称脱敏，嵌套私密字段不泄露后代，默认值和样例不进入公开文档', () => {
  for (const key of ['access_token', 'Authorization', 'data[0].pwd', 'api-Key', '令牌']) assert.ok(privateField(key));
  const req = { schema: JSON.stringify({ properties: {
    password: { type: 'string', default: 'private13', description: 'do-not-print' },
    session: { properties: { nestedPrivate: { type: 'number' } } },
    public: { type: 'boolean', examples: ['private1'], enum: ['private2'], const: 'private3' },
    hint: { type: 'string', description: 'Bearer do-not-print' },
    note: { type: 'string', description: 'ID {{__APIKIT_PRIVATE__}}' },
    url: { type: 'string', description: 'https://example.invalid/?password=do-not-print' },
    user: { type: 'string', description: 'https://user:do-not-print@example.invalid/' },
  } }) };
  assert.equal(hidesExample(req), false);
  both(contractDocument(req), text => {
    assert.match(text, /string/);
    assert.match(text, /••••••/);
    assert.match(text, /public/);
    assert.doesNotMatch(text, /private|password|do-not-print|session|__APIKIT/i);
  });
});

test('同名字段的私密策略跟随引用，写入专用或密码格式的字段禁止公开响应样例', () => {
  const req = { schema: JSON.stringify({ items: { properties: { pin: ref('凭证') } } }) };
  for (const flags of [{ format: 'password' }, { writeOnly: true }]) {
    const project = { models: { 凭证: { ...flags, description: 'private-note', properties: {
      child: { type: 'integer' },
    } } } };
    assert.equal(hidesExample(req, project), true);
    both(contractDocument(req, project), text => assert.doesNotMatch(text, /pin|凭证|private-note|child/));
    assert.equal(hidesExample({ request_schema: req.schema }, project), false);
  }
});

test('缺失、远程、递归和复合结构保守省略示例及不可靠的引用内容', () => {
  const project = { models: { A: ref('B'), B: { properties: { parent: ref('A') } } } };
  for (const schema of [ref('A'), ref('Missing'), ref('constructor'), { $ref: 'https://example.invalid/private' },
    { oneOf: [{ writeOnly: true }] }, { additionalProperties: { writeOnly: true } }]) {
    const req = { schema: JSON.stringify(schema) };
    assert.equal(hidesExample(req, project), true);
    both(contractDocument(req, project), text => {
      assert.match(text, /未解析|循环引用|未展开/);
      assert.doesNotMatch(text, /example\.invalid|private|Missing|constructor/);
    });
  }
});

test('允许同一模型多次引用，处理成员名与说明中的表格语法和 HTML', () => {
  const project = { models: { Row: { properties: {
    'a.b': { type: 'number', description: '<img src=x> | 名称\n| [链接](地址)' },
  } } } };
  const req = { schema: JSON.stringify({ properties: { first: ref('Row'), second: ref('Row') } }) };
  const result = contractDocument(req, project);
  assert.equal(hidesExample(req, project), false);
  both(result, text => {
    assert.match(text, /first/);
    assert.match(text, /second/);
    assert.match(text, /&lt;img src=x&gt;/);
    assert.doesNotMatch(text, /<img|循环引用/);
  });
  assert.ok(result.markdown.includes('first\\["a.b"\\]'));
  assert.ok(result.markdown.includes('\\| 名称 \\| \\[链接\\]'));
});

test('空白结构、无效源文、重复键及超限输入均有明确边界', () => {
  assert.deepEqual(contractDocument({}), { html: '', markdown: '', hideExample: false });
  assert.equal(hidesExample({}), false);
  assert.equal(hidesExample({ validate_response: true }), true);
  both(contractDocument({ validate_response: true }), text => assert.match(text, /请先设置响应结构/));
  for (const schema of [{}, '{"type":', '{"type":"string","type":"number"}', '"private"',
    'x'.repeat(262145), ' '.repeat(262145) + '{}', JSON.stringify({ description: '名'.repeat(90000) })]) {
    assert.equal(hidesExample({ schema }), true);
    both(contractDocument({ schema }), text => {
      assert.match(text, /无法预览|省略/);
      assert.doesNotMatch(text, /private/);
    });
  }
});

test('高扇出模型引用有展开上限，限制模型总量和深度', () => {
  const project = { models: { A: { properties: Object.fromEntries(Array.from(
    { length: 100 }, (_, i) => ['field' + i, { type: 'string' }],
  )) } } };
  const req = { schema: JSON.stringify({ properties: Object.fromEntries(
    Array.from({ length: 100 }, (_, i) => ['row' + i, ref('A')]),
  ) }) };
  assert.equal(hidesExample(req, project), true);
  const result = contractDocument(req, project);
  assert.ok(result.html.match(/scope="row"/g).length <= 512);
  assert.match(result.markdown, /仅展示部分结构/);
  for (let i = 0; i < 32; i++) project.models['A' + i] = ref('A' + (i + 1));
  const deep = contractDocument({ schema: JSON.stringify(ref('A0')) }, project);
  assert.match(deep.markdown, /嵌套过深/);
});
