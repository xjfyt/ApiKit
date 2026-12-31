import test from 'node:test';
import assert from 'node:assert/strict';
import { suggestions } from '../completion.js';

const saved = (body, extra) => ({ body, body_kind: 'json', module_id: 'shop', ...extra });
const pre = (key, extra) => ({ enabled: true, key, value: 'never-display', ...extra });
const request = { module_id: 'shop', pre: [pre('sku'), pre('商品2')] };
const project = { requests: [
  saved('{"sku":"never-display","items":[{"price":42,"商品2":null},{"units":{{count}}}]}'),
  saved('{"sku":"other-value","ref":1}'),
] };

function complete(marked, extra) {
  const caret = marked.indexOf('|'), value = marked.replace('|', '');
  return suggestions({ value, caret, request, project, json: true, ...extra });
}
const labels = (marked, extra) => complete(marked, extra).map(item => item.label);
function insert(marked, label, extra) {
  const item = complete(marked, extra).find(item => item.label === label);
  assert.ok(item, 'Missing ' + label + ' in ' + marked);
  const { text, start, end, selectStart = start + text.length, selectEnd = selectStart } = item;
  const value = marked.replace('|', '');
  const result = value.slice(0, start) + text + value.slice(end);
  return { result, selected: result.slice(selectStart, selectEnd), caret: selectStart };
}

test('field completion follows object and array paths, handles partial words and selects the new value', () => {
  assert.deepEqual(labels('{|}', { manual: true }), ['sku', 'items', 'ref']);
  assert.deepEqual(labels('{"items":[{}, {"|}]}'), ['price', '商品2', 'units']);
  assert.deepEqual(labels('{"items":{"|}}'), []);
  assert.deepEqual(labels('{"items":[{"商|"}]}'), ['商品2']);
  assert.equal(insert('{"items":[{"商|"}]}', '商品2').result, '{"items":[{"商品2": ""}]}');
  assert.deepEqual(insert('{S|}', 'sku'), { result: '{"sku": ""}', selected: '""', caret: 8 });
  assert.equal(insert('{"sk|}', 'sku').result, '{"sku": ""}');
  assert.equal(insert('{"sk|"}', 'sku').result, '{"sku": ""}');
});

test('preserve mid-key suffix punctuation and literal values including large numbers', () => {
  assert.equal(insert('{"s|omething" : 9007199254740993}', 'sku').result, '{"sku" : 9007199254740993}');
  assert.equal(insert('{"items":[{"Pr|ice":1}]}', 'price').result, '{"items":[{"price":1}]}');
  assert.equal(insert('{"🤍": "},\\":",\n  s|:{{id}}}', 'sku').result, '{"🤍": "},\\":",\n  "sku":{{id}}}');
  assert.equal(insert('{"\\u0073|":"x"}', 'sku').result, '{"sku":"x"}');
  assert.deepEqual(labels('{"s\\|":"x"}'), []);
});

test('avoid duplicate keys on either side without excluding names inside other objects', () => {
  const input = '{"\\u0073ku": 1, |, "child": [{"ref":0}], "items": []}';
  assert.deepEqual(labels(input, { manual: true }), ['ref']);
  assert.equal(insert(input, 'ref', { manual: true }).result,
    '{"\\u0073ku": 1, "ref": "", "child": [{"ref":0}], "items": []}');
  assert.deepEqual(labels('{"sku":1,"s|"}'), []);
  assert.deepEqual(labels('{"items":[{"price": 42, "p|"},{"units": 1}]}'), []);
});

test('manual template works without samples, automatic hints stay quiet outside a key or value', () => {
  const options = { manual: true, project: {} };
  assert.equal(insert('{|}', '新字段', options).selected, 'key');
  for (const marked of ['{|}', '[|]', '|', '{"x"|: 1}', '{"x": "S|"}', '{"x": 33|}', '{"x": |33}', '{}|']) {
    assert.deepEqual(complete(marked), [], marked);
  }
  assert.deepEqual(labels('{"x": t|}'), ['true']);
  assert.deepEqual(labels('{"x": fal|}'), ['false']);
  assert.deepEqual(labels('[n|]'), ['null']);
  assert.deepEqual(labels('{"x": |}'), ['""', '{}', '[]', '0', 'true', 'false', 'null', '{{sku}}', '{{商品2}}']);
  assert.deepEqual(insert('[|]', '{}', options), { result: '[{}]', selected: '', caret: 2 });
  assert.equal(insert('{"x": |}', '[]').caret, 7);
});

test('variable completions consume paired delimiters while preserving the path, query or enclosing object', () => {
  const url = { json: false };
  assert.deepEqual(labels('https://example.test/{{|', url), ['{{sku}}', '{{商品2}}']);
  assert.deepEqual(labels('https://example.test/|', url), []);
  assert.equal(insert('/{{ Sk|u }}/list?q=1', '{{sku}}', url).result, '/{{sku}}/list?q=1');
  assert.equal(insert('/{{商|}/list', '{{商品2}}', url).result, '/{{商品2}}/list');
  assert.equal(insert('{"value":{{s|}', '{{sku}}').result, '{"value":{{sku}}}');
  assert.equal(insert('{"value":{{s|ku}}}', '{{sku}}').result, '{"value":{{sku}}}');
  assert.equal(insert('{"value":"☁️ {{商|}}!"}', '{{商品2}}').result, '{"value":"☁️ {{商品2}}!"}');
  assert.equal(insert('{"value":"a|b"}', '{{sku}}', { manual: true }).result, '{"value":"a{{sku}}b"}');
  assert.equal(insert('/a|b', '{{sku}}', { ...url, manual: true }).result, '/a{{sku}}b');
});

test('partial references repair a single closer without eating an enclosing object brace or nearby text', () => {
  const url = { json: false };
  for (const path of ['/{{sk|u}/x', '/{{sk}|/x', '/{{sk|u/x', '/{{sk}|}/x']) {
    assert.equal(insert(path, '{{sku}}', url).result, '/{{sku}}/x');
  }
  assert.equal(insert('/{{sk|.json', '{{sku}}', url).result, '/{{sku}}.json');
  assert.equal(insert('{"v":"{{sk|}"}', '{{sku}}').result, '{"v":"{{sku}}"}');
  assert.equal(insert('{"v":"{{sk}|"}', '{{sku}}').result, '{"v":"{{sku}}"}');
  assert.equal(insert('{"v":{{sk|u}', '{{sku}}').result, '{"v":{{sku}}}');
  assert.equal(insert('{"v":{{sk|u}}}', '{{sku}}').result, '{"v":{{sku}}}');
  assert.equal(insert('[{{sk|}]', '{{sku}}').result, '[{{sku}}]');
  assert.equal(insert('{{sk|}', '{{sku}}').result, '{{sku}}');
  assert.deepEqual(labels('{{sku}}|', url), []);
});

test('only names of enabled, non-private pre assignments are offered, never their values', () => {
  const preRows = [pre('Public'), pre(' Public '), pre('ignore', { enabled: false }),
    pre('hidden'), pre('hidden', { secret: true }), pre('upload', { file: true }),
    pre('ignored', { value: '{{__APIKIT_PRIVATE__}}' }), pre('access_token'), pre('Auth'),
    pre('__APIKIT_PRIVATE__'), pre('x.user.password'), pre('a/b'), pre('bearer'), pre('secret-key')];
  const options = { json: false, request: { pre: preRows }, project: { environments: [{ vars: [pre('env')] }] } };
  assert.deepEqual(labels('{{|', options), ['{{Public}}']);
  assert.ok(!JSON.stringify(complete('{{|', options)).includes('never-display'));
  assert.deepEqual(labels('{{p|', options), ['{{Public}}']);
});

test('samples are scoped to saved requests in this module, private names and private branches stay hidden', () => {
  const current = saved('{"draft":1}');
  const options = { request: current, manual: true, project: {
    requests: [current, saved('{"other":1}', { module_id: 'other' }), saved('{"text":1}', { body_kind: 'text' }),
      saved('{"secretRequest":1}', { secret: true }), saved('not JSON'), saved('{"ok":"never-display","__proto__":1,'
        + '"constructor":0,"密码":2,"masked":"{{__APIKIT_PRIVATE__}}","accessToken":{"deep":1},"x-api-key":3}',
        { schema: '{"response":1}', example: '{"example":1}', pre: [pre('unrelated')] })],
    suites: [{ requests: [saved('{"scenario":1}')] }], environments: [{ vars: [pre('env')] }],
  } };
  assert.deepEqual(labels('{|}', options), ['ok']);
  assert.ok(!JSON.stringify(complete('{|}', options)).includes('never-display'));
  assert.deepEqual(labels('{"accessToken":{"d|"}}', options), []);
});

test('malformed and oversized inputs are bounded, offsets never split UTF-16 surrogate pairs', () => {
  const many = Array.from({ length: 100 }, (_, i) => 'item' + i);
  const entries = Object.fromEntries(many.map(key => [key, 1]));
  const options = { project: { requests: [saved(JSON.stringify(entries))] }, request: { ...request, pre: many.map(key => pre(key)) } };
  for (const marked of ['{i|}', '{{|', '{"x":|}']) assert.equal(complete(marked, options).length, 30);
  assert.deepEqual(complete(' '.repeat(512 * 1024) + '{{|'), []);
  assert.deepEqual(complete('['.repeat(200) + 't|'), []);
  assert.deepEqual(complete('{"broken\\q": 1, "s|"}'), []);
  assert.deepEqual(complete('{i|}', { project: { requests: [saved('{"item":"' + 'x'.repeat(256 * 1024) + '"}')] } }), []);
  for (const caret of [-1, 1, 1.2, 3]) assert.deepEqual(suggestions({ value: '🤍', caret, request, manual: true }), []);
});

const objectModel = properties => ({ type: 'object', properties });
const withModel = properties => ({
  project: { ...project, models: { order: objectModel(properties) }, model_modules: { order: 'shop' } },
});

test('prefer module models before matching request keys, deduplicate and honor the default module', () => {
  const options = withModel({ urgent: { type: 'boolean' }, sku: { type: 'integer' } });
  options.project.models.foreign = objectModel({ unrelated: { type: 'string' } });
  options.project.model_modules.foreign = 'other';
  options.project.models.global = objectModel({ unassigned: { type: 'string' } });
  const keys = labels('{"|"}', options);
  assert.deepEqual(keys.slice(0, 2).sort(), ['sku', 'urgent']);
  assert.deepEqual(keys.slice(2), ['items', 'ref']);
  assert.deepEqual(labels('{"sku": 3, "u|"}', options), ['urgent']);
  assert.deepEqual(labels('{"s|", "sku": 3}', options), []);
  assert.equal(insert('{S|}', 'sku', options).result, '{"sku": 0}');
  assert.equal(insert('{"sk|u" : 9007199254740993}', 'sku', options).result, '{"sku" : 9007199254740993}');
  assert.deepEqual(labels('{"|"}', { ...options, request: { module_id: '' } }), ['unassigned']);
  assert.deepEqual(labels('{"|"}', { request: {}, project: { models: { order: options.project.models.global } } }), ['unassigned']);
});

test('model templates place the caret inside pairs and select scalar placeholders', () => {
  const templates = { string: '""', boolean: 'true', integer: '0', number: '0', array: '[]', object: '{}', null: 'null' };
  for (const [type, literal] of Object.entries(templates)) {
    const options = withModel({ 字段2: { type } });
    const marker = '{"🤍": 1, "字|"}', before = '{"🤍": 1, "字段2": ';
    const paired = ['string', 'object', 'array'].includes(type);
    assert.deepEqual(insert(marker, '字段2', options), {
      result: before + literal + '}', selected: paired ? '' : literal, caret: before.length + Number(paired),
    }, type);
    const values = labels('{"字段2": |}', options);
    assert.equal(values[0], literal, type);
    assert.equal(values.filter(item => item === literal).length, 1, type);
  }
});

test('manual completion at the end of an object appends a field without rewriting the body', () => {
  const options = { ...withModel({ count: { type: 'integer' } }), manual: true };
  assert.equal(insert('{}|', 'count', options).result, '{"count": 0}');
  const appended = insert('{\n    "id": 9007199254740993\n}\n|', 'count', options);
  assert.equal(appended.result, '{\n    "id": 9007199254740993,\n    "count": 0\n}\n');
  assert.equal(appended.selected, '0');
  assert.equal(insert('{"id":{{sku}}}|', 'count', options).result, '{"id":{{sku}}, "count": 0}');
  assert.ok(!labels('{"count": 3}|', options).includes('count'));
  assert.deepEqual(labels('{}|', { ...options, manual: false }), []);
  assert.deepEqual(labels('[]|', options), []);
});

test('descend through properties and array items for field and value hints, then use same-path requests', () => {
  const options = withModel({
    items: { type: 'array', items: objectModel({ cost: { type: 'number' }, price: { type: 'integer' } }) },
    other: objectModel({ cost: { type: 'boolean' } }),
  });
  const fields = labels('{"items":[{}, {"|"}]}', options);
  assert.deepEqual(fields.slice(0, 2).sort(), ['cost', 'price']);
  assert.deepEqual(fields.slice(2), ['商品2', 'units']);
  assert.equal(labels('{"items":[{"cost":|}]}', options)[0], '0');
  assert.equal(labels('{"other":{"cost":|}}', options)[0], 'true');
  assert.deepEqual(labels('{"items":{"co|"}}', options), []);
  assert.equal(insert('{"items":[{"Co|"}]}', 'cost', options).selected, '0');
  assert.deepEqual(labels('{"items":[{"cost":f|}]}', options), ['false']);
});

test('model metadata and response schemas never supply sample values or leaked keys', () => {
  const options = withModel({
    title: { type: 'string', default: 'private-default', example: 'private-example',
      enum: ['private-enum'], description: 'private-description' },
    extra: { type: 'object', default: { privateDefaultKey: 1 }, example: { privateExampleKey: 1 } },
  });
  options.request = { ...request, example: '{"privateResponse":1}',
    schema: JSON.stringify(objectModel({ privateResponseKey: { type: 'number' } })) };
  const fields = complete('{"|"}', options), values = complete('{"title":|}', options);
  assert.equal(insert('{"ti|"}', 'title', options).result, '{"title": ""}');
  assert.doesNotMatch(JSON.stringify([fields, values]), /private/i);
  assert.deepEqual(labels('{"extra":{"private|"}}', options), []);
});

test('write-only and password names and subtrees cannot resurface via request fallback', () => {
  const nested = objectModel({ concealed: { type: 'string' } });
  const options = withModel({
    publicId: { type: 'integer' },
    billing: { ...nested, writeOnly: true },
    pin: { ...nested, format: 'password' },
    contacts: { type: 'array', items: objectModel({ restricted: { ...nested, writeOnly: true } }) },
    accessToken: nested,
  });
  const branch = { concealed: 'never-display', copied: 'never-display' };
  options.project.requests = [saved(JSON.stringify({
    billing: branch, pin: branch, contacts: [{ restricted: branch }], accessToken: branch, fallback: 1,
  }))];
  assert.deepEqual(labels('{"|"}', options).sort(), ['contacts', 'fallback', 'publicId']);
  assert.deepEqual(labels('{"contacts":[{"re|"}]}', options), []);
  for (const marked of ['{"billing":{"c|"}}', '{"pin":{"c|"}}', '{"accessToken":{"c|"}}',
    '{"contacts":[{"restricted":{"c|"}}]}']) assert.deepEqual(labels(marked, options), [], marked);
});

const ref = key => ({ $ref: '#/components/schemas/' + key });
function bound(schema, models = {}) {
  const options = withModel({ unrelated: { type: 'number' }, items: { type: 'boolean' } });
  options.request = { ...request, request_schema: JSON.stringify(schema) };
  Object.assign(options.project.models, models);
  return options;
}

test('nullable unions prefer the first non-null type for field insertion and value hints', () => {
  const properties = {
    count: { type: ['null', 'integer'] },
    flags: { type: ['array', 'null', 'boolean'], items: { type: ['null', 'boolean'] } },
    empty: { type: ['null'] },
  };
  for (const options of [bound(objectModel(properties)), bound(ref('Order'), { Order: objectModel(properties) }),
    withModel(properties)]) {
    assert.equal(insert('{c|}', 'count', options).result, '{"count": 0}');
    assert.equal(labels('{"count":|}', options)[0], '0');
    assert.equal(insert('{f|}', 'flags', options).result, '{"flags": []}');
    assert.equal(labels('{"flags":[|]}', { ...options, manual: true })[0], 'true');
    assert.equal(labels('{"empty":|}', options)[0], 'null');
  }
});

test('request schema controls field and value hints even when unrelated same-module data exists', () => {
  const options = bound({ properties: { title: { type: 'string', default: 'never-display' },
    items: { items: objectModel({ available: { type: 'boolean' } }) } } });
  assert.deepEqual(labels('{"|"}', options), ['title', 'items']);
  assert.equal(complete('{"i|"}', options)[0].detail, '请求字段 · 数组');
  assert.equal(insert('{i|}', 'items', options).result, '{"items": []}');
  assert.equal(labels('{"items": |}', options)[0], '[]');
  assert.equal(labels('{"items":[|]}', { ...options, manual: true })[0], '{}');
  assert.deepEqual(labels('{"items":[{"|"}]}', options), ['available']);
  assert.deepEqual(labels('{"items":{"|"}}', options), []);
  assert.equal(insert('{"items":[{"a|"}]}', 'available', options).selected, 'true');
  assert.doesNotMatch(JSON.stringify(complete('{"|"}', options)), /never-display/);
  options.request.request_schema = JSON.stringify(objectModel({ updated: { type: 'integer' } }));
  assert.deepEqual(labels('{"|"}', options), ['updated']);
  options.request.request_schema = '  \n ';
  assert.deepEqual(labels('{"|"}', options), ['unrelated', 'items', 'sku', 'ref']);
});

test('project references follow escaped names, aliases and recursive items at the current body path', () => {
  const options = bound(ref('目录~1树~0'), {
    '目录/树~': ref('Node'),
    Node: objectModel({ count: ref('Count'), children: { type: 'array', items: ref('Node') } }),
    Count: { type: 'integer', example: 123, enum: [1, 2] },
  });
  assert.deepEqual(labels('{"|"}', options), ['count', 'children']);
  assert.deepEqual(labels('{"children":[{"children":[{"|"}]}]}', options), ['count', 'children']);
  assert.equal(insert('{"children":[{c|}]}', 'count', options).result, '{"children":[{"count": 0}]}');
  assert.equal(labels('{"count":|}', options)[0], '0');
  options.project.models.Count = { type: 'boolean' };
  assert.equal(labels('{"count":|}', options)[0], 'true');
  delete options.project.models.Count;
  assert.deepEqual(labels('{"|"}', options), ['children']);
});

test('invalid, missing or cyclic bindings never fall through to module hints and keep manual templates', () => {
  const options = bound({}, { A: ref('B'), B: ref('A'), 'A/B': objectModel({ leaked: {} }) });
  for (const source of ['{', '{}', '[]', 'null', JSON.stringify(ref('missing')), JSON.stringify(ref('A')),
    JSON.stringify(ref('A/B')), JSON.stringify(ref('A~2B')), JSON.stringify(ref('constructor')),
    JSON.stringify({ $ref: 'https://example.test/foreign' }),
    JSON.stringify({ properties: { ignored: { description: 'x'.repeat(256 * 1024) } } })]) {
    options.request.request_schema = source;
    assert.deepEqual(labels('{"|"}', options), []);
    assert.deepEqual(labels('{|}', { ...options, manual: true }), ['新字段']);
    assert.equal(labels('{"items":|}', options)[0], '""');
    assert.ok(labels('{"items":|}', options).includes('[]'));
  }
});

test('strict objects do not offer an extra field once all declared keys are present', () => {
  const options = { ...bound(ref('Strict'), {
    Strict: { ...objectModel({ count: { type: 'integer' } }), additionalProperties: false },
  }), manual: true };
  assert.deepEqual(labels('{}|', options), ['count']);
  assert.deepEqual(labels('{"count":2}|', options), []);
  assert.deepEqual(labels('{"count":2, |}', options), []);
});

test('an alias chain is limited to sixteen links per property or array item', () => {
  const models = Object.fromEntries(Array.from({ length: 16 }, (_, i) => ['M' + i, ref('M' + (i + 1))]));
  models.M16 = objectModel({ child: ref('M1') });
  const options = bound(ref('M0'), models);
  assert.deepEqual(labels('{"|"}', options), []);
  options.request.request_schema = JSON.stringify(ref('M1'));
  assert.deepEqual(labels('{"child":{"|"}}', options), ['child']);
});

test('private annotations are honored on every edge of an explicit reference and its descendants', () => {
  const branch = objectModel({ concealed: { type: 'integer' } });
  const options = bound(objectModel({
    publicId: { type: 'integer' }, server: { ...ref('Public'), readOnly: true },
    billing: ref('Protected'), code: ref('Pin'), accessToken: ref('Public'),
    members: { type: 'array', items: ref('Protected') },
  }), {
    Public: branch, Protected: { ...ref('Public'), writeOnly: true }, Pin: { ...branch, format: 'Password' },
  });
  assert.deepEqual(labels('{"|"}', options), ['publicId', 'members']);
  for (const marked of ['{"server":{"|"}}', '{"billing":{"|"}}', '{"code":{"|"}}',
    '{"accessToken":{"|"}}', '{"members":[{"|"}]}']) assert.deepEqual(labels(marked, options), [], marked);
  assert.equal(labels('{"code":{"concealed":|}}', options)[0], '""');
});
