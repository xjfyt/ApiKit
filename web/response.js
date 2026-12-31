// All response content stays inert. The sole API operation here asks the
// authenticated project server to format the sent request, never to run it.
import { esc, icon, copy, markdown } from './ui.js'

const MAX_FORMAT = 256 * 1024
const eventCache = new WeakMap()

export function prettyJSON(text) {
  if (typeof text !== 'string' || !text || text.length > MAX_FORMAT) return null
  try { JSON.parse(text) } catch { return null }
  // Preserve duplicate fields, escape sequences and integers larger than 2^53.
  const tokens = text.match(/"(?:[^"\\]|\\.)*"|[{}[\]:,]|[^\s{}[\]:,"]+/g)
  if (!tokens || tokens.length > 20_000) return null
  let depth = 0
  const result = []
  const indent = () => result.push('\n', '  '.repeat(depth))
  for (const [i, t] of tokens.entries()) {
    if (t === '{' || t === '[') {
      result.push(t)
      if (++depth > 48) return null
      if (tokens[i + 1] !== '}' && tokens[i + 1] !== ']') indent()
    } else if (t === '}' || t === ']') {
      depth--
      if (tokens[i - 1] !== '{' && tokens[i - 1] !== '[') indent()
      result.push(t)
    } else if (t === ',') {
      result.push(',')
      indent()
    } else if (t === ':') {
      result.push(': ')
    } else {
      const type = tokens[i + 1] === ':' ? 'key' : t[0] === '"' ? 'str' : /[tfn]/.test(t[0]) ? 'lit' : 'num'
      result.push(`<span class="res-${type}">${esc(t)}</span>`)
    }
  }
  return numberedCode(result.join(''))
}

function numberedCode(html) {
  const rows = html.split('\n').length
  if (rows > 5000) return `<pre class="res-code">${html}</pre>`
  const numbers = Array.from({length: rows}, (_, i) => i + 1).join('&#10;')
  return `<pre class="res-code" data-lines="${numbers}">${html}</pre>`
}

function snippetCode(text) {
  if (text.length > MAX_FORMAT) return raw(text)
  // Highlight quoted strings and a small shared keyword set. Copying uses
  // the original server string so even HTTP/1.1 CRLF delimiters survive.
  const tokens = /"(?:[^"\\\n]|\\.)*"?|'(?:[^'\\\n]|\\.)*'?|\b(?:await|async|class|const|curl|fn|from|func|function|import|let|new|package|print|public|return|static|use|var|wget)\b/g
  const result = []
  let position = 0
  for (const match of text.matchAll(tokens)) {
    if (result.length > 10000) return raw(text)
    const value = match[0]
    const type = value.startsWith('"') || value.startsWith("'") ? 'str' : 'lit'
    result.push(esc(text.slice(position, match.index)), `<span class="res-${type}">${esc(value)}</span>`)
    position = match.index + value.length
  }
  result.push(esc(text.slice(position)))
  return numberedCode(result.join(''))
}

const raw = text => `<pre class="res-code">${esc(text)}</pre>`
const code = text => prettyJSON(text) || raw(text)
const ms = n => Number.isFinite(n) ? (n === 0 ? '&lt;1 ms' : `${n} ms`) : '—'
const bytes = n => n < 1024 ? `${n} B` : n < 1048576 ? `${(n / 1024).toFixed(1)} KiB` : `${(n / 1048576).toFixed(2)} MiB`
const notice = text => `<div class="res-notice">${icon('alert', 14)}<span>${esc(text)}</span></div>`
const empty = text => `<div class="res-empty">${esc(text)}</div>`
const tool = (id, name, title) => `<button type="button" class="icon-btn" data-res="${id}" title="${title}" aria-label="${title}">${icon(name, 16)}</button>`

function timing(r) {
  const t = r.timing || {}
  const rows = [
    ['DNS 解析', t.dns_ms],
    ['连接时间', t.connect_ms, t.reused ? '连接复用' : null],
    ['收到响应头', r.status ? r.head_ms : null],
    ['首个正文块', t.first_byte_ms],
    ...(r.llm?.streaming ? [['首 Token', r.llm.first_token_ms]] : []),
    ['读取时间', t.read_ms],
    ['总耗时', r.elapsed_ms],
  ]
  return `<div class="res-times">${rows.map(([name, value, note]) => {
    const ratio = Number.isFinite(value) && r.elapsed_ms > 0 ? Math.min(100, value / r.elapsed_ms * 100) : 0
    return `<div><span>${name}</span><span class="res-track">${Number.isFinite(value) ? `<i style="width:${ratio}%"></i>` : ''}</span><b>${note || ms(value)}</b></div>`
  }).join('')}<p class="muted">服务端计时。连接时间包含 DNS，各阶段可能重叠。横线表示未观测到。</p></div>`
}

function headers(rows) {
  if (!rows.length) return empty('没有对应的响应头')
  return `<dl class="res-fields">${rows.map(row =>
    `<dt>${esc(row.key)}</dt><dd>${esc(row.value)}</dd>`).join('')}</dl>`
}

function checks(rows) {
  if (!rows.length) return empty('在「后置操作」中添加断言，发送后在这里查看结果')
  return `<div class="res-checks">${rows.map(row =>
    `<div><b class="${row.passed ? 'res-good' : 'res-bad'}">${row.passed ? '通过' : '失败'}</b>
     <strong>${esc(row.label)}</strong><span>预期　${esc(row.expected)}</span><span>实际　${esc(row.actual)}</span></div>`
  ).join('')}</div>`
}

// Reconstruct visible text deltas only. At the last frame, use the canonical
// output assembled by apikit-core (including non-incremental final messages).
function frameEdits(event) {
  const edits = []
  if (event.truncated || !event.data || event.data.length > MAX_FORMAT) return edits
  let data
  try { data = JSON.parse(event.data) } catch { return edits }
  if (!data || typeof data !== 'object') return edits
  const array = value => Array.isArray(value) ? value : []
  const put = (i, j, text, replace = false) => {
    if (typeof text === 'string' && text)
      edits.push({ i: Number.isSafeInteger(i) ? i : 0, j: Number.isSafeInteger(j) ? j : 0, text, replace })
  }
  const part = (i, j, p) => {
    if (p?.type === 'output_text') put(i, j, p.text, true)
    if (p?.type === 'refusal') put(i, j, p.refusal, true)
  }
  const i = data.output_index
  const j = data.content_index
  switch (data.type || event.name) {
    case 'response.output_text.delta':
    case 'response.refusal.delta': put(i, j, data.delta); break
    case 'response.output_text.done': put(i, j, data.text, true); break
    case 'response.refusal.done': put(i, j, data.refusal, true); break
    case 'response.content_part.done': part(i, j, data.part); break
    case 'response.output_item.done': array(data.item?.content).forEach((p, k) => part(i, k, p)); break
    case 'response.completed':
      array(data.response?.output).forEach((item, n) => array(item?.content).forEach((p, k) => part(n, k, p)))
      if (!edits.length) put(0, 0, data.response?.output_text, true)
      if (edits.length) edits[0].clear = true
      break
    case 'content_block_start': put(data.index, 0, data.content_block?.text); break
    case 'content_block_delta':
      if (data.delta?.type === 'text_delta') put(data.index, 0, data.delta.text)
      break
    default:
      array(data.choices).forEach((choice, n) => {
        const delta = choice?.delta
        const idx = choice?.index ?? n
        put(idx, 0, delta?.content)
        put(idx, 0, delta?.refusal)
        array(delta?.content).forEach((p, k) => put(idx, k, p?.text))
      })
      array(data.candidates).forEach((candidate, n) =>
        array(candidate?.content?.parts).forEach(p => { if (!p?.thought) put(candidate?.index ?? n, 0, p?.text) }))
  }
  return edits
}

export function modelText(r, frame) {
  const events = r.stream?.events
  if (!events?.length || frame >= events.length - 1) return r.llm.text || ''
  if (!eventCache.has(events)) eventCache.set(events, events.map(frameEdits))
  const edits = eventCache.get(events)
  const blocks = new Map()
  for (let n = 0; n <= frame; n++) {
    for (const edit of edits[n]) {
      if (edit.clear) blocks.clear()
      const key = edit.i + ':' + edit.j
      const prior = blocks.get(key)
      if (!prior && blocks.size >= 4096) continue
      if (!prior || edit.replace) blocks.set(key, {...edit})
      else prior.text += edit.text
    }
  }
  let previous
  const separator = ['Chat Completions', 'Gemini'].includes(r.llm.protocol) ? '\n\n---\n\n' : '\n\n'
  return [...blocks.values()].sort((a, b) => a.i - b.i || a.j - b.j).map(({i, text}) => {
    const prefix = previous != null && i !== previous ? separator : ''
    previous = i
    return prefix + text
  }).join('')
}

function model(r, frame) {
  const output = r.llm
  const final = !(frame < r.stream?.events?.length - 1)
  const text = modelText(r, frame)
  const meta = [esc(output.protocol), esc(output.model)]
  if (output.streaming && output.first_token_ms != null) meta.push(`首 Token ${ms(output.first_token_ms)}`)
  if (final) {
    if (output.input_tokens != null) meta.push(`输入 ${esc(output.input_tokens)}`)
    if (output.output_tokens != null) meta.push(`输出 ${esc(output.output_tokens)}`)
    if (output.total_tokens != null) meta.push(`共 ${esc(output.total_tokens)} Tokens`)
    if (output.finish_reason) meta.push(esc(output.finish_reason))
  }
  const formatted = !final && text.length > 32 * 1024 ? raw(text) : markdown(text)
  return `<div class="res-model-meta">${meta.filter(Boolean).map(v => `<span>${v}</span>`).join('')}</div>
    ${final && output.error ? notice(output.error) : ''}
    ${final && !output.complete && !output.error ? notice('模型输出不完整') : ''}
    ${text ? formatted : empty(final ? '无模型正文' : '等待正文增量')}
    ${final && output.reasoning ? `<details><summary>思考摘要</summary>${markdown(output.reasoning)}</details>` : ''}
    ${final && output.tools ? `<details><summary>工具调用</summary>${code(output.tools)}</details>` : ''}`
}

function indexOfFrame(events, preview) {
  return Math.min(events.length - 1, Math.max(0, preview.frame ?? events.length - 1))
}

function frameContent(r, frame, withModel) {
  const e = r.stream.events[frame]
  return `${withModel ? `<article class="res-answer">${model(r, frame)}</article>` : ''}
    <article class="res-detail">
      <div class="res-model-meta"><strong>${esc(e.name || 'message')}</strong>
        <span>#${esc(e.seq)}</span><span>${ms(e.elapsed_ms)}</span><span>+${esc(e.delta_ms)} ms</span>
        ${e.id ? `<span>ID ${esc(e.id)}</span>` : ''}
      </div>
      ${e.truncated ? notice('事件已截断') : ''}${code(e.data)}
    </article>`
}

function replay(r, preview, withModel) {
  const {events, dropped} = r.stream
  const frame = indexOfFrame(events, preview)
  const speed = preview.speed || 1
  const skipped = withModel && events.some(e => e.truncated || e.data?.length > MAX_FORMAT)
  return `<div class="res-replay">
    ${dropped ? notice(`仅保留最近 ${events.length} 条事件，已丢弃 ${dropped} 条`) : ''}
    ${skipped ? notice('中间帧跳过超长或截断的事件，末帧显示汇总正文') : ''}
    <div class="res-controls">
      ${tool('play', 'play', '回放')}${tool('back', 'chevron-left', '上一条')}${tool('next', 'chevron-right', '下一条')}
      <input type="range" aria-label="当前事件" data-res-frame min="0" max="${events.length - 1}" value="${frame}">
      <output>${frame + 1} / ${events.length}</output>
      <select aria-label="回放倍速" data-res-speed>${[0.25, 0.5, 1, 2, 4, 8].map(n =>
        `<option value="${n}" ${speed === n ? 'selected' : ''}>${n}×</option>`).join('')}</select>
    </div>
    <div class="res-sse ${withModel ? 'res-split' : ''}">
      ${withModel ? '' : `<div class="res-events">${events.map((e, i) =>
        `<button data-res-event="${i}" aria-pressed="${frame === i}"><span>#${esc(e.seq)}</span>
         <b class="truncate">${esc(e.name || 'message')}</b><span>${ms(e.elapsed_ms)}</span></button>`
      ).join('')}</div>`}
      <div class="res-frame">${frameContent(r, frame, withModel)}</div>
    </div>
  </div>`
}

// Index is the public order of apikit_core::codegen::CLIENTS.
const languages = [
  ['Shell', 'terminal', [[0, 'cURL'], [13, 'PowerShell'], [14, 'HTTPie'], [15, 'wget']]],
  ['JavaScript', 'javascript', [[2, 'fetch']]],
  ['Python', 'python', [[1, 'requests'], [16, 'http.client']]],
  ['Node.js', 'nodejs', [[3, 'axios']]],
  ['Go', 'go', [[4, 'net/http']]],
  ['Java', 'java', [[5, 'HttpClient']]],
  ['Swift', 'swift', [[7, 'URLSession']]],
  ['PHP', 'php', [[8, 'cURL']]],
  ['Rust', 'rust', [[9, 'reqwest']]],
  ['C#', 'csharp', [[6, 'HttpClient']]],
  ['Kotlin', 'kotlin', [[10, 'OkHttp']]],
  ['Ruby', 'ruby', [[11, 'Net::HTTP']]],
  ['HTTP', 'globe', [[12, 'HTTP/1.1']]],
]
const getLanguage = i => languages.find(([, , libs]) => libs.some(([id]) => id === i)) || languages[0]

function clientIcon(name) {
  if (name === 'terminal' || name === 'globe') return icon(name, 15)
  return `<img src="/clients/${name}.png" width="16" height="16" alt="">`
}

function actual({response, sent, preview, canRun}) {
  const index = preview.client || 0
  const current = getLanguage(index)
  const summary = response.actual ? raw(response.actual) : empty('没有发送记录')
  return `<div class="res-actual">${summary}
    ${sent && canRun ? `<h3>请求代码</h3>
      <div class="res-clients">
        <div class="res-languages">${languages.map(([lang, logo, libs], i) =>
          `<button data-res-client="${libs[0][0]}" aria-pressed="${current === languages[i]}">${clientIcon(logo)}${lang}</button>`
        ).join('')}</div>
        <div class="res-libs">${current[2].map(([id, label]) =>
          `<button data-res-client="${id}" aria-pressed="${id === index}">${label}</button>`
        ).join('')}<div class="spacer"></div>${tool('snippet', 'copy', '复制请求代码')}</div>
        <div class="res-snippet" aria-live="polite">正在生成请求代码…</div>
      </div>` : ''}
    </div>`
}

function responseTabs(ctx) {
  const r = ctx.response
  const rows = r.headers || []
  const events = r.stream?.events || []
  const assertions = r.checks || []
  const cookies = rows.filter(row => row.key.toLowerCase() === 'set-cookie')
  const views = []
  if (r.llm) views.push(['model', '模型输出', () => events.length
    ? replay(r, ctx.preview, true) : `<article class="res-answer">${model(r)}</article>`])
  if (events.length) views.push(['events', `SSE 事件 ${events.length}`, () => replay(r, ctx.preview, false)])
  views.push(
    ['pretty', '格式化', () => r.body ? code(r.body) : empty('响应正文为空')],
    ['raw', '原文', () => r.body ? raw(r.body) : empty('响应正文为空')],
    ['headers', `Headers ${rows.length}`, () => headers(rows)],
    ['cookies', `Cookies ${cookies.length}`, () => headers(cookies)],
    ['actual', '实际请求', () => actual(ctx)],
    ['checks', '断言' + (assertions.length ? ` ${assertions.filter(v => v.passed).length}/${assertions.length}` : ''), () => checks(assertions)],
    ['timing', '耗时', () => timing(r)],
  )
  return views
}

function status(r) {
  const tone = r.status >= 400 || r.error ? 'res-bad' : r.status >= 300 ? 'res-warn' : 'res-good'
  const label = ({200: 'OK', 201: 'Created', 204: 'No Content'})[r.status] || ''
  return `<span class="res-status ${tone}">${r.status ? esc(r.status) : '失败'} ${label}</span>
    <button data-res-tab="timing" title="查看耗时明细">${icon('clock', 14)}${ms(r.elapsed_ms)}</button>
    <span class="res-size">${icon('box', 14)}${bytes(r.size || 0)}</span>`
}

export function renderResponse(ctx) {
  const r = ctx.response
  if (!r || ctx.running) {
    return `<section class="res-pane">
      <header class="res-head"><strong>响应</strong></header>
      <div class="res-placeholder" role="status">
        <span class="res-mark ${ctx.running ? 'res-busy' : ''}">${icon(ctx.running ? 'refresh' : 'arrows', 23)}</span>
        <strong>${ctx.running ? '正在等待服务端响应…' : '等待发送请求'}</strong>
        <span>${ctx.running ? '接收完成后可查看耗时和事件' : '发送后可查看响应、断言和请求代码'}</span>
      </div>
    </section>`
  }
  const views = responseTabs(ctx)
  const [key, , render] = views.find(([id]) => id === ctx.preview.view) || views[0]
  return `<section class="res-pane" data-res-view="${key}">
    <header class="res-head">
      <div class="res-tabs" role="group" aria-label="响应视图">${views.map(([id, label]) =>
        `<button type="button" data-res-tab="${id}" aria-pressed="${id === key}">${label}</button>`
      ).join('')}</div>
      <div class="res-stats">${status(r)}
        ${ctx.sent && ctx.canRun ? `<button class="res-show-client" data-res-tab="actual" data-res="show-client" title="查看请求代码" aria-label="查看请求代码">${icon('code', 16)}<span>请求代码</span></button>` : ''}
        ${tool('copy', 'copy', '复制当前视图')}
        ${r.body ? tool('download', 'download', '下载响应文本') : ''}
      </div>
    </header>
    ${r.error ? notice(r.error) : ''}${r.truncated ? notice('响应已截断，仅显示服务端保留的内容') : ''}
    <div class="res-body">${render()}</div>
  </section>`
}

function reveal(container, child, vertical = false) {
  if (!child) return
  const outer = container.getBoundingClientRect()
  const inner = child.getBoundingClientRect()
  if (vertical) {
    if (inner.top < outer.top || inner.bottom > outer.bottom)
      container.scrollTop += inner.top - outer.top - outer.height / 2
  } else if (inner.left < outer.left || inner.right > outer.right) {
    container.scrollLeft += inner.left - outer.left - 8
  }
}

async function loadSnippet(pane, ctx) {
  const target = pane.querySelector('.res-snippet')
  if (!target) return
  const {preview, cloudId, sent} = ctx
  const index = preview.client || 0
  const cached = preview.snippet?.index === index ? preview.snippet : null
  try {
    const snippet = cached || await ctx.api(`/api/projects/${encodeURIComponent(cloudId)}/codegen`, {
      method: 'POST', body: { request: sent, index, version: preview.version },
    })
    if (!pane.isConnected || (preview.client || 0) !== index) return
    // Cache one response at most, not one copy of a large body per language.
    preview.snippet = {...snippet, index}
    target.innerHTML = (snippet.warnings || []).map(notice).join('') + snippetCode(snippet.code)
    if (pane.dataset.showClient) showClient(pane)
  } catch (error) {
    if (pane.isConnected) target.innerHTML = notice(error.message)
  }
}

// The player only touches the current pane. Replacing it (switching tabs,
// changing projects or sending again) stops the next animation frame.
function mountReplay(pane, ctx) {
  const slider = pane.querySelector('[data-res-frame]')
  if (!slider) return
  const {response, preview} = ctx
  const {events} = response.stream
  const withModel = pane.dataset.resView === 'model'
  const list = pane.querySelector('.res-events')
  const player = pane.querySelector('[data-res="play"]')
  const frame = pane.querySelector('.res-frame')
  const output = pane.querySelector('output')
  let current = indexOfFrame(events, preview)
  let timer
  let cursor = events[current].elapsed_ms
  let start

  function select(index) {
    index = Math.min(events.length - 1, Math.max(0, index))
    if (current === index) return
    if (list) {
      list.children[current].setAttribute('aria-pressed', 'false')
      list.children[index].setAttribute('aria-pressed', 'true')
      reveal(list, list.children[index], true)
    }
    current = preview.frame = index
    slider.value = String(index)
    output.value = `${index + 1} / ${events.length}`
    frame.innerHTML = frameContent(response, index, withModel)
    const answer = frame.querySelector('.res-answer')
    if (answer) answer.scrollTop = answer.scrollHeight
  }

  function seek(index) {
    pause()
    select(index)
    cursor = events[current].elapsed_ms
  }

  function pause() {
    if (timer != null) cursor += (performance.now() - start) * (preview.speed || 1)
    cancelAnimationFrame(timer)
    timer = null
    player.innerHTML = icon('play', 16)
    player.title = '回放'
    player.setAttribute('aria-label', player.title)
  }

  function tick(now) {
    if (!pane.isConnected) return
    const until = cursor + (now - start) * (preview.speed || 1)
    let index = current
    while (index + 1 < events.length && events[index + 1].elapsed_ms <= until) index++
    select(index)
    if (index === events.length - 1) pause()
    else timer = requestAnimationFrame(tick)
  }

  function play() {
    if (current === events.length - 1) seek(0)
    start = performance.now()
    player.innerHTML = icon('stop', 16)
    player.title = '暂停'
    player.setAttribute('aria-label', player.title)
    timer = requestAnimationFrame(tick)
  }

  if (list) reveal(list, list.children[current], true)
  pane.querySelector('[data-res-speed]').onchange = event => {
    const now = performance.now()
    if (timer != null) {
      cursor += (now - start) * (preview.speed || 1)
      start = now
    }
    preview.speed = Number(event.target.value)
  }
  slider.oninput = () => seek(slider.valueAsNumber)
  player.onclick = () => timer != null ? pause() : play()
  pane.querySelector('[data-res="back"]').onclick = () => seek(current - 1)
  pane.querySelector('[data-res="next"]').onclick = () => seek(current + 1)
  if (list) list.onclick = event => {
    const button = event.target.closest('[data-res-event]')
    if (button) seek(Number(button.dataset.resEvent))
  }
}

function showClient(pane) {
  const body = pane.querySelector('.res-body')
  const top = body.querySelector('.res-clients').getBoundingClientRect().top
  body.scrollTop += top - body.getBoundingClientRect().top
}

function copyText(pane, {response, preview}, snippet) {
  if (snippet) return preview.snippet?.index === (preview.client || 0) ? preview.snippet.code : null
  switch (pane.dataset.resView) {
    case 'model': return modelText(response, preview.frame ?? Infinity)
    case 'events': return response.stream.events[indexOfFrame(response.stream.events, preview)].data
    case 'actual': return response.actual
    case 'raw': return response.body
    case 'pretty': return pane.querySelector('.res-body pre')?.textContent
    default: return pane.querySelector('.res-body').innerText
  }
}

export function mountResponse(root, ctx) {
  const pane = root.querySelector('.res-pane')
  if (!pane?.dataset.resView) return
  const {preview} = ctx
  const tabs = pane.querySelector('.res-tabs')
  reveal(tabs, tabs.querySelector('[aria-pressed="true"]'))
  const langs = pane.querySelector('.res-languages')
  if (langs) reveal(langs, langs.querySelector('[aria-pressed="true"]'))
  loadSnippet(pane, ctx)
  mountReplay(pane, ctx)
  pane.onclick = async event => {
    const button = event.target.closest('button')
    if (!button) return
    const {resTab, resClient, res} = button.dataset
    if (resTab || resClient != null) {
      if (resTab) preview.view = resTab
      if (resClient != null) preview.client = Number(resClient)
      const scroll = pane.querySelector('.res-body').scrollTop
      root.innerHTML = renderResponse(ctx)
      mountResponse(root, ctx)
      if (resClient != null) root.querySelector('.res-body').scrollTop = scroll
      if (res === 'show-client') {
        const mounted = root.querySelector('.res-pane')
        mounted.dataset.showClient = 'true'
        showClient(mounted)
      }
      if (event.detail === 0) {
        const target = resTab ? `.res-tabs [data-res-tab="${resTab}"]` : `[data-res-client="${resClient}"]`
        root.querySelector(target)?.focus({preventScroll: true})
      }
    } else if (res === 'copy' || res === 'snippet') {
      const text = copyText(pane, ctx, res === 'snippet')
      if (!text) return ctx.toast('暂无可复制的内容')
      try {
        await copy(text)
        ctx.toast(res === 'snippet' ? '请求代码已复制' : '已复制', 'success')
      } catch { ctx.toast('复制失败，请手动选择文本', 'error') }
    } else if (res === 'download') {
      const link = document.createElement('a')
      link.href = URL.createObjectURL(new Blob([ctx.response.body], {type: 'text/plain;charset=utf-8'}))
      link.download = 'response.txt'
      link.click()
      setTimeout(() => URL.revokeObjectURL(link.href), 1000)
    }
  }
}
