import assert from 'node:assert/strict'
import test from 'node:test'
import { editSchema, inferSchema, openSchema, parseSchema } from '../schema.js'

test('允许空白草稿、对象和布尔结构，拒绝丢失重复键或数值精度', () => {
  assert.deepEqual(parseSchema('  '), { type: 'object', properties: {} })
  assert.equal(parseSchema('true'), true)
  assert.equal(parseSchema('false'), false)
  assert.deepEqual(parseSchema('{"minimum":0.0,"maximum":0e3}'), { minimum: 0, maximum: 0 })
  const source = { title: '保留 : "文本" 和 \\ 路径', minimum: 2.5 }
  assert.deepEqual(parseSchema(JSON.stringify(source)), source)
  for (const raw of [
    '{', 'null', '[]', '2', '"text"', '{"properties":[]}', '{"required":[false]}',
    '{"required":["key","key"]}', '{"type":["string","string"]}', '{"properties":{"id":{},"\\u0069d":{}}}',
    '{"maximum":9007199254740993}', '{"enum":[1e400]}', '{"multipleOf":0.10000000000000001}'
  ]) assert.throws(() => parseSchema(raw), raw)
})

test('更改数组元素的嵌套属性并同步必填项，保留同名兄弟字段和未声明的要求', () => {
  const root = {
    type: 'object', properties: {
      sku: { type: 'string' },
      list: {
        type: 'array', minItems: 1, items: {
          type: 'object', properties: {
            sku: { type: 'string', pattern: '^[A-Z]', description: '原字段' },
            count: { type: 'integer', minimum: 1 }
          },
          required: ['sku', 'external'], additionalProperties: false
        }
      }
    }, required: ['sku']
  }
  const before = structuredClone(root)
  const path = ['list', null]
  const renamed = editSchema(root, [...path, 'sku'], { name: '商品/编号~' })
  const updated = editSchema(renamed, [...path, '商品/编号~'], { description: '新字段' })
  const item = updated.properties.list.items
  assert.deepEqual(item.required, ['商品/编号~', 'external'])
  assert.deepEqual(item.properties['商品/编号~'], { type: 'string', pattern: '^[A-Z]', description: '新字段' })
  assert.equal(renamed.properties.list.items.properties['商品/编号~'].description, '原字段')
  assert.equal(Object.hasOwn(item.properties, 'sku'), false)
  assert.equal(item.additionalProperties, false)
  assert.equal(updated.properties.list.minItems, 1)
  assert.deepEqual(updated.properties.sku, root.properties.sku)
  assert.deepEqual(updated.required, ['sku'])
  const removed = editSchema(updated, [...path, '商品/编号~'], { remove: true }).properties.list.items
  assert.deepEqual(removed.required, ['external'])
  assert.deepEqual(removed.properties, { count: { type: 'integer', minimum: 1 } })
  assert.deepEqual(root, before)
})

test('新增对象字段后可修改类型、反复设置和取消必填', () => {
  let schema = editSchema(parseSchema(''), [], { add: 'meta' })
  assert.equal(schema.properties.meta.type, 'string')
  schema = editSchema(schema, ['meta'], { type: 'object' })
  schema = editSchema(schema, ['meta'], { add: 'active' })
  schema = editSchema(schema, ['meta', 'active'], { type: 'boolean' })
  schema = editSchema(schema, ['meta', 'active'], { required: true })
  schema = editSchema(schema, ['meta', 'active'], { required: true })
  assert.deepEqual(schema.properties.meta.required, ['active'])
  const optional = editSchema(schema, ['meta', 'active'], { required: false })
  assert.deepEqual(optional.properties.meta.required ?? [], [])
  assert.equal(optional.properties.meta.properties.active.type, 'boolean')
})

test('按字面量处理特殊属性名，路径不会读取继承属性或拆分点号', () => {
  const fields = ['__proto__', 'constructor', 'toString', '0', 'a.b', 'a/b', 'items']
  let schema = parseSchema('')
  for (const name of fields) schema = editSchema(schema, [], { add: name })
  schema = editSchema(schema, ['__proto__'], { required: true })
  schema = editSchema(schema, ['a.b'], { name: 'a[0]' })
  for (const name of fields.filter(f => f !== 'a.b').concat('a[0]')) {
    assert.equal(Object.hasOwn(schema.properties, name), true)
    assert.equal(schema.properties[name].type, 'string')
  }
  assert.deepEqual(schema.required, ['__proto__'])
  assert.throws(() => editSchema(schema, ['valueOf'], { required: true }))
  assert.deepEqual(parseSchema(JSON.stringify(schema)), schema)
})

test('补齐数组元素定义并嵌套对象，改为任意类型时保留说明', () => {
  let schema = editSchema({ type: 'array', minItems: 2 }, [], { defineItems: true })
  assert.throws(() => editSchema(schema, [], { defineItems: true }))
  schema = editSchema(schema, [null], { type: 'object' })
  schema = editSchema(schema, [null], { add: 'code' })
  schema = editSchema(schema, [null, 'code'], { type: '', description: '可变', required: true })
  assert.deepEqual(schema.items, {
    type: 'object', properties: { code: { description: '可变' } }, required: ['code']
  })
  assert.equal(schema.minItems, 2)
  assert.throws(() => editSchema(schema, [null], { type: '' }))
})

test('修改无关字段时保留模型引用、枚举与组合约束，不允许直接改写受约束的类型', () => {
  const root = {
    type: 'object', 'x-owner': 'sample', properties: {
      detail: { $ref: '#/components/schemas/Product' },
      state: { type: 'string', enum: ['pending', 'ready'] },
      price: { oneOf: [{ type: 'number' }, { type: 'null' }] },
      options: false
    }
  }
  const changed = editSchema(root, [], { add: 'other' })
  assert.equal(changed['x-owner'], 'sample')
  for (const [key, value] of Object.entries(root.properties)) {
    assert.deepEqual(changed.properties[key], value)
    assert.throws(() => editSchema(root, [key], { type: 'integer' }), key)
  }
})

test('嵌套字段含转义字符且被本地指针引用时，阻止删改它与父级字段名', () => {
  const root = {
    type: 'object', properties: {
      list: { type: 'array', items: { type: 'object', properties: { 'a/b~': { type: 'integer' } } } },
      ref: { $ref: '#/properties/list/items/properties/a~1b~0' }
    }
  }
  for (const path of [['list'], ['list', null, 'a/b~']]) {
    assert.throws(() => editSchema(root, path, { name: 'other' }))
    assert.throws(() => editSchema(root, path, { remove: true }))
  }
  const changed = editSchema(root, ['list', null], { add: 'a' })
  assert.equal(changed.properties.list.items.properties.a.type, 'string')
  assert.equal(changed.properties.ref.$ref, root.properties.ref.$ref)
  const dependent = { properties: { list: { type: 'array', items: {} }, ref: { $ref: '#/properties/list/items' } } }
  assert.throws(() => editSchema(dependent, ['list'], { type: 'string' }))
})

test('冲突名称、无效路径和破坏子树的类型修改均保留原草稿', () => {
  const root = { type: 'object', properties: { sku: { type: 'string' }, name: { type: 'string' } }, required: ['external'] }
  const before = structuredClone(root)
  for (const [path, patch] of [
    [[], { add: 'sku' }], [['sku'], { name: 'name' }], [['sku'], { name: ' ' }],
    [[], { add: 'external' }], [['sku'], { name: 'external' }],
    [['missing'], { remove: true }], [[], { type: 'string' }], [['sku'], { add: 'field' }],
    [[], { add: 'a\nb' }], [[], { add: '字'.repeat(86) }]
  ]) {
    assert.throws(() => editSchema(root, path, patch))
    assert.deepEqual(root, before)
  }
})

test('从全部嵌套数组合并字段，数值向上兼容且不引入样本值或必填限制', () => {
  const result = inferSchema(JSON.stringify([
    { items: [], extra: true, id: 58950 },
    { items: [{ price: 2, code: 'private-sample' }], id: 30481, extra: null },
    { items: [{ price: 2.75, flag: null }], id: 42 }
  ]))
  assert.deepEqual(result, {
    type: 'array', items: { type: 'object', properties: {
      id: { type: 'integer' }, extra: {},
      items: { type: 'array', items: { type: 'object', properties: {
        price: { type: 'number' }, code: { type: 'string' }, flag: { type: 'null' }
      } } }
    } }
  })
})

test('示例值不会写入结构，解析错误不回显敏感内容', () => {
  const marker = 'PRIVATE-FIXTURE'
  const source = JSON.stringify({ name: marker, account: { password: marker, token: marker } })
  const result = inferSchema(source)
  assert.equal(result.properties.name.type, 'string')
  assert.equal(JSON.stringify(result).includes(marker), false)
  for (const parse of [parseSchema, inferSchema]) {
    assert.throws(() => parse(source + marker), err => !err.message.includes(marker))
  }
})

test('示例中保留小数或指数的类型信息，在混合类型中也检查过深的分支', () => {
  const { properties } = inferSchema('{"1.0":1,"price":2.0,"ratio":3e1,"note":"1.2"}')
  assert.deepEqual(properties, {
    '1.0': { type: 'integer' }, price: { type: 'number' }, ratio: { type: 'number' }, note: { type: 'string' }
  })
  assert.throws(() => inferSchema('[null,' + '['.repeat(16) + 'true' + ']'.repeat(16) + ']'))
})

test('空数组和混合类型不猜测元素类型，重复数据行不会耗尽字段预算', () => {
  for (const source of ['[]', '[{},null]', '[true,2]', '["3",3]']) {
    assert.deepEqual(inferSchema(source), { type: 'array', items: {} })
  }
  assert.deepEqual(inferSchema('false'), { type: 'boolean' })
  assert.deepEqual(inferSchema(JSON.stringify(Array(2048).fill(2))), { type: 'array', items: { type: 'integer' } })
})

test('拒绝无效示例、过深或过大结构，按字节限制字段名和正文', () => {
  const nested = count => '['.repeat(count) + '1' + ']'.repeat(count)
  const fields = count => JSON.stringify(Object.fromEntries(Array.from({ length: count }, (_, i) => [String(i), i])))
  for (const source of [
    '  ', '{', '{"id":0,"\\u0069d":1}', '{" ":2}', '{"\\n":3}',
    JSON.stringify({ ['字'.repeat(86)]: 1 }), JSON.stringify('字'.repeat(90_000)),
    nested(17), fields(512)
  ]) assert.throws(() => inferSchema(source))
  assert.doesNotThrow(() => inferSchema(nested(16)))
  assert.equal(Object.keys(inferSchema(fields(511)).properties).length, 511)
})

test('只读调用不打开对话框也不触发应用回调', () => {
  openSchema({ source: '{}', readonly: true, apply: () => assert.fail('只读草稿不应被改写') })
})
