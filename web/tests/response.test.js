import test from 'node:test'
import assert from 'node:assert/strict'
import { renderResponse, mountResponse, modelText, prettyJSON } from '../response.js'

const sample = changes => ({
  status: 200, elapsed_ms: 102, head_ms: 51, size: 512, body: '{"ok":true}',
  timing: { connect_ms: 4, dns_ms: 0, read_ms: 51, first_byte_ms: 60 },
  actual: 'GET https://example.invalid/test', checks: [], headers: [], ...changes,
})
const sse = (events, protocol = 'Responses') => sample({
  llm: { protocol, streaming: true, first_token_ms: 0, complete: true, text: '**汇总正文**' },
  stream: { events: events.map((item, i) => ({
    seq: i + 1, elapsed_ms: 5 + i * 100, delta_ms: i ? 100 : 0, data: JSON.stringify(item),
  })) },
})
const render = (response, view, extra = {}) => renderResponse({response, preview: {view}, ...extra})

test('JSON 格式化保留重复字段、原始数值和转义', () => {
  const text = String.raw`{"n":9007199254740993,"n":-0.100e+2,"a":["a\"b",false,null,{},[]]}`
  const html = prettyJSON(text)
  assert.equal((html.match(/&quot;n&quot;/g) || []).length, 2)
  assert.match(html, /9007199254740993/)
  assert.match(html, /-0\.100e\+2/)
  assert.match(html, /a\\&quot;b/)
  assert.equal(prettyJSON('{'), null)
  assert.equal(prettyJSON('['.repeat(100) + ']'.repeat(100)), null)
  assert.equal(prettyJSON('"' + 'x'.repeat(256 * 1024) + '"'), null)
})

test('响应、工具输出、Markdown 和事件详情只展示文本', () => {
  const content = '<script>alert(1)</script><img src="https://example.invalid/a">'
  const r = sse([{ type: 'response.output_text.delta', delta: content }])
  Object.assign(r, {
    body: JSON.stringify({[content]: content}), error: content, actual: content,
    headers: [{key: 'set-cookie', value: content}],
    checks: [{label: content, actual: content, expected: content}],
  })
  Object.assign(r.llm, { text: content, reasoning: content, tools: content, model: content })
  r.stream.events[0].name = content
  for (const tab of ['pretty', 'raw', 'model', 'events', 'headers', 'cookies', 'checks', 'actual']) {
    const html = render(r, tab)
    assert.doesNotMatch(html, /<(?:script|img)\b/i)
    assert.match(html, /&lt;script&gt;/)
  }
})

test('耗时区分零值和未观测阶段，非流式不推断首 Token', () => {
  const html = render(sample({llm: {streaming: false}, timing: {reused: true, read_ms: 0}}), 'timing')
  assert.match(html, /连接复用/)
  assert.match(html, /&lt;1 ms/)
  assert.match(html, /—/)
  assert.doesNotMatch(html, /首 Token/)
  assert.match(render(sse([{}]), 'timing'), /首 Token/)
})

test('Responses 回放支持稀疏序号、终态修订及倒退定位', () => {
  const r = sse([
    {type: 'response.output_text.delta', output_index: 99, delta: 'B'},
    {type: 'response.output_text.delta', delta: 'A'},
    {type: 'response.output_text.done', text: 'AB'},
    {type: 'response.completed', response: { output_text: 'Final' }},
    {},
  ])
  assert.equal(modelText(r, 1), 'A\n\nB')
  assert.equal(modelText(r, 2), 'AB\n\nB')
  assert.equal(modelText(r, 3), 'Final')
  assert.equal(modelText(r, 4), '**汇总正文**')
  assert.equal(modelText(r, 0), 'B')
  const html = render(r, 'model')
  assert.match(html, /<strong>汇总正文<\/strong>/)
  assert.match(html, /res-detail/)
  assert.match(html, /data-res-frame/)
})

test('回放拼接多个文本块并分离思考内容', () => {
  const cases = [
    ['Chat Completions', {choices: [{delta: {content: [{text: 'A'}, {text: 'B'}], reasoning_content: 'other'}}]}],
    ['Anthropic Messages', {type: 'content_block_delta', delta: {type: 'text_delta', text: 'AB'}}],
    ['Gemini', {candidates: [{content: {parts: [{text: 'A'}, {thought: true, text: 'hidden'}, {text: 'B'}]}}]}],
  ]
  for (const [protocol, data] of cases) {
    const r = sse([data, {}, {}], protocol)
    assert.equal(modelText(r, 0), 'AB')
    r.stream.events = [{...r.stream.events[0], truncated: true}, ...r.stream.events.slice(1)]
    assert.equal(modelText(r, 0), '')
    assert.match(render(r, 'model'), /跳过超长或截断/)
  }
  assert.match(render(sample({ stream: {events: [{name: 'ping', data: 'hello'}]}})), /data-res-view="events"/)
})

test('请求代码仅使用发送时快照，并遵循核心客户端顺序', async () => {
  const request = {method: 'GET', url: 'https://example.invalid/test'}
  const ctx = {
    preview: { view: 'actual', client: 16, version: 7 }, cloudId: 'synthetic',
    canRun: true, request: {url: 'unsent'}, sent: request, response: sample(),
  }
  assert.match(renderResponse(ctx), /http\.client/)
  assert.match(renderResponse({...ctx, preview: {}}), /data-res="show-client"/)
  assert.match(renderResponse(ctx), /\/clients\/python\.png/)
  assert.doesNotMatch(renderResponse({...ctx, canRun: false}), /data-res-client/)
  assert.doesNotMatch(renderResponse({...ctx, sent: null}), /data-res-client/)
  const target = {}
  const pane = {
    isConnected: true, dataset: {resView: 'actual'},
    querySelector: selector => selector === '.res-snippet' ? target
      : selector === '.res-tabs' ? {querySelector: () => null} : null,
  }
  const calls = []
  ctx.api = async (...args) => {
    calls.push(args)
    return {code: '<script>inert</script>', warnings: ['<img>']}
  }
  mountResponse({querySelector: () => pane}, ctx)
  await Promise.resolve()
  assert.deepEqual(calls, [['/api/projects/synthetic/codegen', {
    method: 'POST', body: { request, version: 7, index: 16 },
  }]])
  assert.doesNotMatch(target.innerHTML, /<script>|<img>/)
  assert.match(target.innerHTML, /&lt;script&gt;/)
})

test('回放从暂停时刻继续，无须再发请求', t => {
  let now = 0
  t.mock.method(performance, 'now', () => now)
  const previous = [globalThis.requestAnimationFrame, globalThis.cancelAnimationFrame]
  t.after(() => { [globalThis.requestAnimationFrame, globalThis.cancelAnimationFrame] = previous })
  let callback
  globalThis.requestAnimationFrame = fn => { callback = fn; return 1 }
  globalThis.cancelAnimationFrame = () => { callback = null }
  const elements = new Map()
  const pane = {
    isConnected: true, dataset: {resView: 'model'},
    querySelector(selector) {
      if (['.res-events', '.res-languages', '.res-snippet'].includes(selector)) return null
      if (!elements.has(selector)) elements.set(selector, {querySelector: () => null, setAttribute() {}})
      return elements.get(selector)
    },
  }
  const ctx = {preview: {frame: 0}, response: sse([{}, {}, {}])}
  mountResponse({querySelector: () => pane}, ctx)
  const play = elements.get('[data-res="play"]')
  play.onclick()
  now = 90
  callback(now)
  play.onclick()
  now = 700
  play.onclick()
  callback(715)
  assert.equal(ctx.preview.frame, 1)
  callback(820)
  assert.equal(ctx.preview.frame, 2)
  assert.equal(callback, null)
})
