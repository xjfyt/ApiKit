import { esc, icon, markdown, uid } from './ui.js';
import { suggestions } from './completion.js';
import { openSchema, parseSchema } from './schema.js';
import { bodyValidationProblem, contractDocument, modelName, privateField } from './contract-doc.js';

// Keep the wire URL authoritative, as in apikit_core::http::query. Query metadata
// records only disabled rows and notes indexed by occurrence of each decoded key.
const newRow = (key = '', value = '') => ({ enabled: true, key, value, description: '', secret: false, file: false });
const decode = raw => new URLSearchParams('x=' + raw).get('x');
const encode = value => encodeURIComponent(value)
  .replace(/[!'()*]/g, ch => '%' + ch.charCodeAt(0).toString(16).toUpperCase())
  .replaceAll('%7B', '{').replaceAll('%7D', '}');

function splitUrl(url) {
  const [, base, query, fragment] = /^([^?#]*)(?:\?([^#]*))?(.*)$/s.exec(url || '');
  const entries = query ? query.split('&').map(raw => {
    const at = raw.indexOf('=');
    const key = at < 0 ? raw : raw.slice(0, at);
    const value = at < 0 ? '' : raw.slice(at + 1);
    return { raw, key, value, row: newRow(decode(key), decode(value)) };
  }) : [];
  return { base, query, fragment, entries };
}

function nextIndex(counts, key) {
  const current = counts.get(key) || 0;
  counts.set(key, current + 1);
  return current;
}

export function readQuery(req) {
  const { notes = {}, disabled = [] } = req.query_state || {};
  const counts = new Map();
  const active = splitUrl(req.url).entries.map(({ row }) => {
    const occurrence = nextIndex(counts, row.key);
    if (Object.hasOwn(notes, row.key)) row.description = notes[row.key][occurrence] ?? '';
    return row;
  });
  const rows = [];
  let offset = 0;
  for (const [index, row] of disabled) {
    while (rows.length < index && offset < active.length) rows.push(active[offset++]);
    rows.push({ ...row, enabled: false, file: false });
  }
  return rows.concat(active.slice(offset));
}

function queryState(rows) {
  const disabled = [], notes = Object.create(null), counts = new Map();
  rows.forEach((row, index) => {
    if (!row.enabled) return disabled.push([index, { ...row }]);
    const occurrence = nextIndex(counts, row.key);
    if (row.description) (notes[row.key] ??= {})[occurrence] = row.description;
  });
  return { disabled, notes };
}

export function writeQuery(req, rows) {
  const { base, query, fragment, entries } = splitUrl(req.url);
  const exact = new Map(), pairs = [];
  const pairId = row => JSON.stringify([row.key, row.value]);
  // Reverse then pop preserves duplicate spelling without shifting large arrays.
  for (let index = entries.length - 1; index >= 0; index--) {
    const entry = entries[index], id = pairId(entry.row);
    if (!exact.has(id)) exact.set(id, []);
    exact.get(id).push(entry.raw);
  }
  rows.forEach((row, index) => {
    const raw = exact.get(pairId(row))?.pop();
    if (!row.enabled) return;
    if (raw !== undefined) return pairs.push(raw);
    if (!row.key && !row.value) return;
    const old = entries[index];
    const part = field => old?.row[field] === row[field] ? old[field] : encode(row[field]);
    pairs.push(part('key') + '=' + part('value'));
  });
  const suffix = pairs.length ? '?' + pairs.join('&') : query === '' ? '?' : '';
  req.url = base + suffix + fragment;
  req.query_state = queryState(rows);
}

// Validation may use JSON.parse, but formatting the parsed result would round
// large numbers, merge duplicate keys and expand escaped strings.
export function formatJson(raw) {
  if (raw.length > 2 * 1024 * 1024) throw new Error('正文过长，请分段编辑');
  const stringOrVar = /"(?:[^"\\]|\\.)*"|\{\{[^{}\r\n]+\}\}/g;
  try {
    JSON.parse(raw.replace(stringOrVar, token => {
      if (!token.startsWith('{{')) return token;
      if (!token.slice(2, -2).trim()) throw new Error();
      return 'null';
    }));
  } catch {
    throw new Error('请检查 JSON 格式和变量引用');
  }
  const tokens = new RegExp(stringOrVar.source + '|[^{}\\[\\]\\s,:"]+|[{}\\[\\],:]', 'g');
  let out = '', depth = 0, previous = '';
  const line = () => '\n' + '  '.repeat(depth);
  for (const [token] of raw.matchAll(tokens)) {
    const closes = token === '}' || token === ']';
    const opens = previous === '{' || previous === '[';
    if (closes) depth--;
    if ((closes && !opens) || (!closes && opens) || previous === ',') out += line();
    out += token === ':' ? ': ' : token;
    if (token === '{' || token === '[') depth++;
    if (depth > 128 || out.length > 8 * 1024 * 1024) throw new Error('格式化结果过长或层级过深');
    previous = token;
  }
  return out;
}

const modes = { debug: '调试', design: '设计', doc: '文档预览' };
const tabs = { query: 'Params', body: 'Body', headers: 'Headers', cookies: 'Cookies', auth: 'Auth', pre: '前置操作', rules: '后置操作', settings: '设置' };
const methods = ['GET', 'POST', 'PUT', 'PATCH', 'DELETE', 'HEAD', 'OPTIONS'];
const tableNames = { query: 'Query 参数', headers: '请求头', cookies: '请求 Cookie', form: '表单参数', pre: '发送前赋值' };
const bodyKinds = { none: 'none', form: 'x-www-form-urlencoded', json: 'JSON', xml: 'XML', text: 'Text' };
const authKinds = { none: 'No Auth', bearer: 'Bearer Token', basic: 'Basic Auth', 'api-key': 'API Key' };
const sources = { status: '状态码', json: 'JSON', header: '响应头', body: '响应正文', time: '耗时 (ms)' };
const operators = { eq: '等于', ne: '不等于', gt: '大于', lt: '小于', contains: '包含', exists: '存在', type: '类型', capture: '提取变量' };

function supported(source, op) {
  if (source === 'json') return true;
  if (source === 'header') return op !== 'type';
  if (source === 'body') return ['eq', 'ne', 'contains', 'capture'].includes(op);
  return ['eq', 'ne', 'lt', 'gt', 'capture'].includes(op);
}

const disabled = condition => condition ? ' disabled' : '';
const check = condition => condition ? ' checked' : '';
const options = (items, current) => items.map(([value, name]) =>
  `<option value="${esc(value)}"${current === value ? ' selected' : ''}>${esc(name)}</option>`
).join('');
const auto = 'autocomplete="off" spellcheck="false" autocapitalize="off"';

function choices(kind, values, current, readonly = false) {
  return `<div class="rq-choices rq-${kind}">${Object.entries(values).map(([id, name]) =>
    `<button data-${kind}="${id}" aria-pressed="${id === current}"${disabled(readonly)}>${name}</button>`
  ).join('')}</div>`;
}

function input(ctx, key, label, hint, type = 'text', attrs = '') {
  const value = ctx.request[key] ?? '';
  if (type === 'password' && value === privateMarker) hint = '请重新输入私密值';
  return `<input data-field="${key}" aria-label="${label}" type="${type}" value="${esc(type === 'password' && value === privateMarker ? '' : value)}"
    placeholder="${esc(hint)}" ${attrs} ${auto}${ctx.readonly ? ' readonly' : ''}>`;
}

function area(ctx, key, label, hint, rows, cls = '') {
  return `<textarea data-field="${key}" aria-label="${label}" class="${cls}" rows="${rows}" placeholder="${esc(hint)}"
    ${auto}${ctx.readonly ? ' readonly' : ''}>${esc(ctx.request[key])}</textarea>`;
}

function tableRows(req, name) {
  return name === 'query' ? readQuery(req) : req[name] || [];
}

const privateMarker = '{{__APIKIT_PRIVATE__}}';

// Do not round-trip the address through URL: it may be incomplete, templated,
// or contain query fields whose original spelling is significant.
export function pathParameters(req) {
  const address = (req.url || '').trim();
  if (!address || address.length > 65536) return [];
  const base = address.split(/[?#]/, 1)[0];
  const path = base.replace(/^(?:https?:\/\/[^/]+|\{\{[^{}]+\}\}(?=\/))/i, '');
  if (!path.includes('{{') || !path.startsWith('/') || (path === base && path.startsWith('//'))) return [];
  const bindings = new Map();
  for (const [index, row] of (req.pre || []).entries()) {
    const key = row.key?.trim();
    // Pre assignments are sequential. Last enabled binding wins.
    if (row.enabled || !req.pre[bindings.get(key)]?.enabled) bindings.set(key, index);
  }
  const unique = new Set();
  const out = [];
  for (const match of path.matchAll(/\{\{([^{}\r\n]+)\}\}/g)) {
    const key = match[1].trim();
    if (!key || unique.has(key) || key === '__APIKIT_PRIVATE__' || key.length > 256 ||
        /[\u0000-\u001f\u007f]/.test(key) || new TextEncoder().encode(key).length > 256) continue;
    unique.add(key);
    const index = bindings.get(key);
    const row = index == null ? null : req.pre[index];
    const state = !row ? '待绑定' : !row.enabled ? '已停用'
      : row.value === privateMarker || !row.value ? '待填写' : '已赋值';
    out.push({ key, index, state });
  }
  return out;
}

function pathBar(ctx, fields) {
  if (!fields.length) return '';
  return `<div class="rq-path" aria-label="路径参数">
    <strong>Path 路径参数</strong><div>${fields.map(({ key, index, state }, i) =>
      `<button data-path="${i}" class="${state === '已赋值' ? 'is-bound' : ''}"${disabled(ctx.readonly)}
        title="${ctx.readonly ? state : index == null ? '在前置操作中新增停用的变量，填写后手动启用' : '定位到前置操作中的变量'}">
        <code>${esc(key)}</code><span>${state}</span>${ctx.readonly ? '' : icon(index == null ? 'plus' : 'arrow-right', 13)}
      </button>`).join('')}</div>
    </div>`;
}

function masked(name, row) {
  return row.secret || row.file || name === 'cookies' || row.value === privateMarker ||
    /(?:token|password|passwd|secret|signature|authorization|cookie|api[-_]?key|session(?:[-_]?id)?|auth|密码|令牌|密钥)$/i.test(row.key);
}

function tableRow(ctx, name, row, i, empty = false) {
  const ro = ctx.readonly;
  const cell = (key, label, hint) => {
    const hide = key === 'value' && masked(name, row);
    return `<input data-cell="${key}" aria-label="${label} ${i + 1}" type="${hide ? 'password' : 'text'}" ${auto}
      value="${esc(hide && row[key] === privateMarker ? '' : row[key])}" placeholder="${hide && row[key] === privateMarker ? '请重新填写' : hint}"
      ${ro || row.file ? 'readonly' : ''}>`;
  };
  return `<div class="rq-line" data-index="${i}" data-placeholder="${empty}">
    <span class="rq-selector"><input type="checkbox" aria-label="启用第 ${i+1} 行" data-toggle${check(row.enabled)}${disabled(ro)}>
      <button data-focus-key aria-label="添加参数">${icon('plus', 15)}</button></span>
    ${cell('key', '参数名', empty ? '添加参数' : '参数名')}
    ${cell('value', '参数值', empty ? '' : '参数值')}
    ${cell('description', '说明', empty ? '' : '可选')}
    ${ro ? '' : `<button class="rq-remove" data-remove title="删除参数" aria-label="删除第 ${i+1} 行">${icon('trash', 14)}</button>`}
  </div>`;
}

function editorTable(ctx, name, rows = tableRows(ctx.request, name)) {
  const limit = ctx.editor.limit || 100;
  const ro = ctx.readonly;
  const more = rows.length > limit;
  return `<div class="rq-tools"><strong>${tableNames[name]}</strong>
    ${name === 'pre' ? `<label>等待 ${input(ctx, 'wait_ms', '等待时间', '0', 'number', 'min="0" max="5000"')} ms</label><small>仅对本次请求生效</small>` : ''}
    <span class="spacer"></span>
    ${ro ? '' : `<button class="btn ghost small" data-batch>${icon('list', 15)}批量编辑</button>`}
    </div>
    <div class="rq-table" data-table="${name}">
      <div class="rq-line rq-head">
        <span class="rq-selector"><input type="checkbox" data-all aria-label="全选或取消全选"${check(rows.length && rows.every(r => r.enabled))}${disabled(ro || !rows.length)}></span>
        <span>${name === 'pre' ? '变量名' : '参数名'}</span><span>${name === 'pre' ? '变量值' : '参数值'}</span><span>说明</span>
      </div>
      ${rows.slice(0, limit).map((row, i) => tableRow(ctx, name, row, i)).join('')}
      ${more ? `<button class="btn ghost" data-more>显示更多 · ${limit} / ${rows.length}</button>` :
        ro ? '' : tableRow(ctx, name, newRow(), rows.length, true)}
    </div>`;
}

// Keep masked values out of the bulk text editor while preserving notes and
// disabled rows across a round trip, including repeated keys.
function bulkText(name, rows) {
  return rows.map((row, index) => {
    const key = /[":=\t\r\n]|^#|^\s|\s$/.test(row.key) ? JSON.stringify(row.key) : row.key;
    const preserve = masked(name, row) || /[\r\n]|^\[保留原值 #/.test(row.value);
    return `${row.enabled ? '' : '# '}${key}: ${preserve ? `[保留原值 #${index+1}]` : row.value}`;
  }).join('\n');
}

function bulkRows(name, rows, text) {
  const used = new Set(), lookup = new Map();
  for (let i = rows.length - 1; i >= 0; i--) {
    const key = rows[i].key;
    if (!lookup.has(key)) lookup.set(key, []);
    lookup.get(key).push(i);
  }
  const result = [];
  for (const [index, line] of text.split(/\r?\n/).entries()) {
    if (!line.trim()) continue;
    const match = /^\s*(# )?("(?:[^"\\]|\\.)*"|[^:=\t]*?) *[:=\t] ?(.*)$/.exec(line);
    if (!match) throw new Error(`第 ${index + 1} 行需要用冒号分隔名称和值`);
    const [, off, keyText, value] = match;
    const key = keyText.startsWith('"') ? JSON.parse(keyText) : keyText.trim();
    const marker = /^\[保留原值 #(\d+)\]$/.exec(value);
    const queue = lookup.get(key);
    while (queue?.length && used.has(queue.at(-1))) queue.pop();
    const previous = marker ? Number(marker[1]) - 1 : queue?.pop();
    const row = rows[previous] || newRow();
    if (marker && (!rows[previous] || used.has(previous) || row.key !== key)) {
      throw new Error(`第 ${index + 1} 行的保留标记无效，请检查名称或填写新值`);
    }
    if (previous !== undefined) used.add(previous);
    result.push({ ...row, enabled: !off, key, value: marker ? row.value : value });
  }
  return result;
}

// Protocol helpers operate only on ordinary POST drafts. Sending and persistence
// go through the same explicit actions and destination policy as any HTTP request.
const mcpVersion = '2025-11-25';
const notification = 'notifications/initialized';
const mcpPresets = {
  initialize: { protocolVersion: mcpVersion, capabilities: {}, clientInfo: { name: 'ApiKit', version: '0.1.0' } },
  [notification]: null,
  'tools/list': {},
  'tools/call': { name: '', arguments: {} },
  'resources/list': {},
  'resources/read': { uri: '' },
  'prompts/list': {},
  'prompts/get': { name: '', arguments: {} },
};
const headerIs = (row, name) => row.key.trim().toLowerCase() === name;
const isObject = item => item !== null && typeof item === 'object' && !Array.isArray(item);

export function protocolTemplate(kind) {
  const graph = kind === 'graphql';
  if (!graph && kind !== 'mcp') throw new Error('无法识别请求模板');
  const payload = graph ? { query: 'query RootType {\n  __typename\n}', variables: {} }
    : { jsonrpc: '2.0', id: 1, method: 'initialize', params: mcpPresets.initialize };
  return {
    name: graph ? 'GraphQL' : 'MCP HTTP', method: 'POST', url: '', body_kind: 'json',
    body: JSON.stringify(payload, null, 2),
    headers: [newRow('Content-Type', 'application/json'), newRow('Accept',
      graph ? 'application/graphql-response+json, application/json' : 'application/json, text/event-stream')],
  };
}

// Preserve the exact JSON for the variables/params object (including duplicate
// member names and large integers). The surrounding envelope must be simple
// and unambiguous, otherwise leave the raw editor as the sole source of truth.
export function protocolFields(req) {
  if (req.method !== 'POST' || req.body_kind !== 'json' || !req.body || req.body.length > 1024 * 1024) return;
  try {
    const body = JSON.parse(req.body);
    if (!isObject(body)) return;
    const graph = typeof body.query === 'string';
    const field = graph ? 'variables' : 'params';
    const keys = graph ? ['operationName', 'query', field] : ['jsonrpc', 'id', 'method', field];
    if (Object.keys(body).some(key => !keys.includes(key))) return;
    if (field in body && !isObject(body[field])) return;
    if (graph) {
      if ('operationName' in body && typeof body.operationName !== 'string') return;
    } else if (body.jsonrpc !== '2.0' || !Object.hasOwn(mcpPresets, body.method) || typeof body.method !== 'string'
      || (body.method === notification ? 'id' in body || field in body
        : !Number.isSafeInteger(body.id) && typeof body.id !== 'string')) return;
    const pretty = formatJson(req.body);
    const members = [...pretty.matchAll(/^  "([^"\\]+)": /gm)];
    if (members.length !== Object.keys(body).length || new Set(members.map(m => m[1])).size !== members.length
        || members.some(m => !keys.includes(m[1]))) return;
    const index = members.findIndex(m => m[1] === field);
    const raw = index < 0 ? '' : pretty.slice(members[index].index + members[index][0].length,
      index + 1 < members.length ? members[index+1].index - 2 : -2).replace(/^  /gm, '');
    if (graph) return { kind: 'graphql', query: body.query, operation: body.operationName || '', raw };
    const version = req.headers?.find(row => row.enabled && headerIs(row, 'mcp-protocol-version'));
    return { kind: 'mcp', method: body.method, rpcId: JSON.stringify(body.id) ?? '', raw,
      version: body.method === 'initialize' ? body.params?.protocolVersion : version?.value || mcpVersion };
  } catch { /* Incomplete JSON stays editable in the raw view. */ }
}

function objectParam(text) {
  try {
    const data = JSON.parse(text);
    if (isObject(data)) return data;
  } catch { /* Only report the field's expected shape, never the raw value. */ }
  throw new Error('请填写有效的 JSON 对象');
}

export function protocolPatch(req, fields) {
  const raw = fields.raw.trim();
  if (fields.kind === 'graphql') {
    if (!fields.query.trim()) throw new Error('请填写 GraphQL 查询');
    const operation = fields.operation.trim();
    if (operation && !/^[_A-Za-z][_0-9A-Za-z]*$/.test(operation)) throw new Error('操作名只能使用字母、数字和下划线，且不能以数字开头');
    if (raw) objectParam(raw);
    const op = operation ? ',"operationName":' + JSON.stringify(operation) : '';
    const vars = raw ? ',"variables":' + raw : '';
    return { body: formatJson('{"query":' + JSON.stringify(fields.query) + op + vars + '}') };
  }

  const { method } = fields;
  if (fields.kind !== 'mcp' || !Object.hasOwn(mcpPresets, method)) throw new Error('请选择 MCP 方法');
  const notify = method === notification, init = method === 'initialize';
  const payload = { jsonrpc: '2.0', method };
  if (!notify) {
    let id;
    try { id = JSON.parse(fields.rpcId); } catch { /* validated below */ }
    if (!Number.isSafeInteger(id) && !(typeof id === 'string' && id.trim())) {
      throw new Error('请求 ID 需为安全整数或带双引号的字符串');
    }
    payload.id = id;
  }
  const params = notify || !raw ? {} : objectParam(raw);
  if (init && (!isObject(params.capabilities) || !params.clientInfo?.name || !params.clientInfo?.version)) {
    throw new Error('初始化参数需包含 capabilities 和 clientInfo 中的 name、version');
  }
  if (['tools/call', 'prompts/get', 'resources/read'].includes(method)) {
    const key = method === 'resources/read' ? 'uri' : 'name';
    if (typeof params[key] !== 'string' || !params[key].trim()) throw new Error('请填写参数 ' + key);
    if ('arguments' in params && !isObject(params.arguments)) throw new Error('arguments 需为 JSON 对象');
  }
  const version = init ? params.protocolVersion : fields.version.trim();
  if (typeof version !== 'string' || !/^\d{4}-\d{2}-\d{2}$/.test(version)) throw new Error('请用 YYYY-MM-DD 格式填写协议版本');
  const headers = (req.headers || []).filter(row => !row.enabled || !headerIs(row, 'mcp-protocol-version'));
  if (!init) {
    const previous = req.headers?.find(row => row.enabled && headerIs(row, 'mcp-protocol-version'));
    headers.push({ ...(previous || newRow('MCP-Protocol-Version')), value: version });
  }
  if (init && headers.some(row => row.enabled && headerIs(row, 'mcp-session-id'))) {
    throw new Error('请先在 Headers 中停用已有的 MCP-Session-Id 再初始化');
  }
  const suffix = notify || !raw ? '' : ',"params":' + raw;
  return { headers, body: formatJson(JSON.stringify(payload).slice(0, -1) + suffix + '}') };
}

function protocolDialog(fields, apply) {
  const dialog = document.createElement('dialog');
  const graph = fields.kind === 'graphql';
  const title = graph ? 'GraphQL 查询' : 'MCP HTTP 消息';
  dialog.className = 'cloud-dialog rq-protocol';
  dialog.setAttribute('aria-label', title);
  dialog.innerHTML = `<form method="dialog" class="col">
    <div class="row"><h2>${title}</h2><span class="spacer"></span><button type="button" class="icon-btn" aria-label="取消">${icon('close')}</button></div>
    ${graph ? `<label class="col">操作名<input name="operation" value="${esc(fields.operation)}" placeholder="可选，多个操作时填写" ${auto}></label>
        <label class="col">查询语句<textarea name="query" class="mono" rows="7" autofocus ${auto}>${esc(fields.query)}</textarea></label>`
      : `<div class="row rq-rpc"><label class="col">方法<select name="methodName" autofocus>
          ${options(Object.keys(mcpPresets).map(key => [key, key]), fields.method)}</select></label>
        <label class="col">请求 ID<input name="rpcId" value="${esc(fields.rpcId)}" ${auto}></label>
        <label class="col">协议版本<input name="version" value="${esc(fields.version)}" ${auto}></label></div>`}
    <label class="col">${graph ? '变量' : '参数'} · JSON<textarea name="raw" class="mono" rows="${graph ? 5 : 9}" placeholder="{}" ${auto}>${esc(fields.raw)}</textarea></label>
    ${graph ? '' : '<p class="muted">先发送 initialize，核对协议版本，再发送 notifications/initialized。网页会隐藏响应中的 MCP-Session-Id。需要该会话标识时，请在桌面端调试。</p>'}
    <output role="alert" class="error-text"></output>
    <div class="row"><span class="muted spacer">应用后请核对请求，再手动发送。</span>
      <button type="submit" class="btn primary">应用到正文</button></div>
    </form>`;
  const form = dialog.querySelector('form');
  const { methodName, rpcId, version, raw } = form.elements;
  if (!graph) {
    const drafts = new Map();
    let method = fields.method;
    const toggle = () => {
      version.parentElement.hidden = method === 'initialize';
      raw.parentElement.hidden = rpcId.parentElement.hidden = method === notification;
    };
    toggle();
    methodName.onchange = () => {
      drafts.set(method, raw.value);
      method = methodName.value;
      raw.value = drafts.get(method) ?? JSON.stringify(mcpPresets[method], null, 2);
      if (!rpcId.value || rpcId.value === fields.rpcId) {
        rpcId.value = JSON.stringify(uid());
      }
      toggle();
    };
  }
  dialog.querySelector('button').onclick = () => dialog.close();
  form.onsubmit = event => {
    event.preventDefault();
    try {
      const input = Object.fromEntries(new FormData(form));
      apply({ ...input, kind: fields.kind, method: input.methodName });
      dialog.close();
    } catch (error) { dialog.querySelector('output').textContent = error.message; }
  };
  dialog.onclose = () => dialog.remove();
  // A response can arrive while editing and replace the whole request pane.
  // Keep this temporary form alive across that repaint.
  document.body.append(dialog);
  dialog.showModal();
}

function protocolButton(fields) {
  return fields ? `<button class="btn small rq-assist" data-protocol="${fields.kind}">${icon('code', 15)}${fields.kind === 'graphql' ? '编辑 GraphQL' : 'MCP 方法'}</button>` : '';
}

function bodyPanel(ctx) {
  const kind = ctx.request.body_kind || 'none';
  const form = kind === 'multipart' || kind === 'form';
  return `<div class="rq-tools">${choices('body', bodyKinds, kind, ctx.readonly)}
    <span class="spacer"></span>
    ${kind === 'json' && !ctx.readonly ? `<span data-assist>${protocolButton(protocolFields(ctx.request))}</span>
      <button class="btn ghost small" data-complete title="补全 JSON 或变量 · Ctrl + 空格" aria-keyshortcuts="Control+Space">${icon('code', 14)}补全</button>
      <button class="btn ghost small" data-format>${icon('braces', 14)}格式化</button>` : ''}
    </div>
    ${kind === 'multipart' || ctx.request.form?.some(row => row.file) ?
      '<p class="rq-note">在线调试不支持 form-data 和文件，请移除文件字段并改用普通表单。</p>' : ''}
    ${kind === 'none' ? '<p class="rq-note">此请求不发送正文。</p>' :
      kind === 'binary' ? '<p class="rq-note">网页端无法读取本地文件。</p>' :
      form ? editorTable(ctx, 'form') : area(ctx, 'body', '请求正文', '输入请求正文，可使用 {{变量名}}', 6, 'rq-body-text mono')}`;
}

function authPanel(ctx) {
  const kind = ctx.request.auth_kind || 'none', basic = kind === 'basic';
  return `<div class="rq-tools">${choices('auth', authKinds, kind, ctx.readonly)}</div>
    ${kind === 'none' ? '<p class="rq-note">未配置鉴权。手动添加的请求头和 Cookie 仍会发送。</p>' : `
    ${basic || kind === 'api-key' ? `<label class="rq-field"><span>${basic ? '用户名' : '请求头名称'}</span>
      ${input(ctx, 'auth_key', basic ? '用户名' : '请求头名称', basic ? 'Username' : 'X-API-Key')}</label>` : ''}
    <label class="rq-field"><span>${basic ? '密码' : kind === 'api-key' ? '密钥' : 'Token'}</span>
      ${input(ctx, 'auth_value', '鉴权值', '使用 {{变量名}}', 'password')}</label>
    <p class="rq-note">${icon('lock', 13)}切换鉴权方式将清空当前凭据。请勿保存或分享真实密钥。</p>`}`;
}

function rulesPanel(ctx) {
  const rows = ctx.request.rules || [], ro = ctx.readonly;
  const field = (key, value, hint) => `<input data-rule="${key}" value="${esc(value)}" aria-label="${hint}" placeholder="${hint}" ${auto}${disabled(ro)}>`;
  return `<div class="rq-tools"><strong>响应断言与提取</strong><span class="spacer"></span>
    ${ro ? '' : `<button class="btn small" data-add="assert">${icon('plus', 14)}添加断言</button>
    <button class="btn small" data-add="capture">${icon('plus', 14)}提取变量</button>`}</div>
    ${ctx.request.validate_response ? `<div class="rq-note rq-check-note">${icon('check', 14)}已开启响应结构校验
      <button class="btn small ghost" data-mode="design">查看设计</button></div>` : ''}
    ${rows.length ? `<div class="rq-table rq-rules">
    <div class="rq-line rq-head"><span>检查对象</span><span>字段路径 / 名称</span><span>操作</span><span>期望值 / 变量名</span></div>
    ${rows.map((r, i) => `<div class="rq-line" data-index="${i}">
      <select aria-label="检查对象" data-rule="source"${disabled(ro)}>${options(Object.entries(sources), r.source)}</select>
      ${r.source === 'json' || r.source === 'header' ? field('path', r.path, r.source === 'json' ? '$.id' : 'Content-Type') : '<span>—</span>'}
      <select aria-label="比较方式" data-rule="op"${disabled(ro)}>${options(Object.entries(operators).filter(([op]) => supported(r.source, op)), r.op)}</select>
      ${r.op === 'capture' ? field('capture', r.capture, '变量名') : r.op === 'exists' ? '<span>—</span>' :
        field('expected', r.expected, r.op === 'type' ? 'string / number / …' : '期望值')}
      ${ro ? '' : `<button class="rq-remove" data-remove aria-label="删除第 ${i+1} 个操作">${icon('trash', 14)}</button>`}
    </div>`).join('')}</div>` : '<p class="rq-note">发送后自动校验响应，也可以提取变量供后续测试步骤使用。</p>'}`;
}


const schemaLabels = { request_schema: '请求结构', schema: '响应结构' };

function linkedModel(source, models) {
  if (!source || source.length > 256 * 1024) return '';
  try {
    const node = parseSchema(source);
    // A $ref with sibling constraints is not interchangeable with a model.
    if (!node?.$ref || Object.keys(node).length !== 1) return '';
    const name = modelName(node.$ref);
    return name && Object.hasOwn(models, name) ? name : '';
  } catch { return ''; }
}

function schemaField(ctx, field) {
  const { request: req, readonly: ro } = ctx;
  const label = schemaLabels[field], models = ctx.project.models || {};
  const names = Object.keys(models), linked = linkedModel(req[field], models);
  return `<section class="rq-wide rq-contract-editor">
    <div class="rq-schema"><strong>${label}</strong>
      ${names.length && !ro ? `<select data-model="${field}" aria-label="${label}关联模型">
        <option value="" disabled${linked ? '' : ' selected'}>关联模型</option>
        ${options(names.map(name => [name, name]), linked)}</select>` : ''}
      ${ro ? '' : `<button class="btn small rq-assist" data-visual="${field}" aria-label="可视化编辑${label}">
        ${icon('layers', 14)}可视化编辑</button>`}
    </div>
    ${area(ctx, field, label, '填写 JSON Schema，或从示例生成字段树', 4, 'mono')}
    <div class="rq-model-link" data-linked="${field}"${linked ? '' : ' hidden'}>
      ${icon('box', 14)}<span>随项目模型更新</span>
      ${ro ? '' : `<button class="btn small ghost" data-detach="${field}" title="复制模型定义并解除关联">转为副本</button>`}
    </div>
    ${field === 'schema' ? `<label class="rq-validate"><input type="checkbox" data-field="validate_response"${check(req.validate_response)}${disabled(ro)}>
      发送后校验响应<small>在「断言」中查看结果</small></label>` : ro ? '' : `
      <div class="rq-schema"><small>使用「调试 → Body」中的 JSON 正文</small>
        <button class="btn small rq-assist" data-validate-body>${icon('check', 14)}校验正文</button>
      </div><output data-body-status role="status"></output>`}
  </section>`;
}

function design(ctx) {
  const { request: req, project, readonly: ro } = ctx;
  const modules = project.modules || [];
  const folders = req.module_id ? modules.find(m => m.id === req.module_id)?.folders || [] : project.folders || [];
  const current = Array.from(new Set(['', ...folders, req.folder || '']));
  const pick = (field, label, items, value) => `<label>${label}<select data-field="${field}"${disabled(ro)}>${options(items, value)}</select></label>`;
  return `<div class="rq-designer"><div class="rq-design">
    <label>接口名称${input(ctx, 'name', '接口名称', '如 查询商品列表')}</label>
    ${pick('quick', '资源类型', [['false', 'HTTP 接口'], ['true', '快捷请求']], String(!!req.quick))}
    ${pick('module_id', '所属模块', [['', '默认模块'], ...modules.map(m => [m.id, m.name])], req.module_id || '')}
    ${pick('folder', '所属目录', current.map(f => [f, f || '根目录']), req.folder || '')}
    <label class="rq-wide">接口说明${area(ctx, 'description', '接口说明', '支持 Markdown，可填写参数约束、调用说明等', 3)}</label>
    ${schemaField(ctx, 'request_schema')}
    ${schemaField(ctx, 'schema')}
    <section class="rq-wide rq-contract-editor">
      <div class="rq-schema"><strong>响应示例</strong>
        ${ro ? '' : `<button class="btn small rq-assist" data-validate-example title="使用当前结构和已保存的项目模型校验示例，无需发送接口请求">${icon('check', 14)}校验示例</button>`}
      </div>
      ${area(ctx, 'example', '响应示例', '添加脱敏后的 JSON 响应示例', 5, 'mono')}
      ${ro ? '' : '<output data-example-status role="status"></output>'}
    </section>
  </div>
  <aside class="rq-live" aria-label="实时文档预览">
    <header>${icon('book', 15)}文档预览<small>实时更新</small></header>
    <div data-live tabindex="0">${preview(ctx)}</div>
  </aside>
  </div>`;
}

// Only public parameter metadata reaches either renderer. Never expand
// templates, embed recent exchanges, or resolve remote schema references.
function sampleBlock(raw) {
  if (!raw?.trim()) return '';
  if (raw.length > 65536) return '内容较长，已省略 JSON 预览。';
  function clean(item, depth) {
    if (depth > 64) throw new Error();
    if (JSON.isRawJSON?.(item)) return item;
    if (item && typeof item === 'object') {
      for (const [key, value] of Object.entries(item)) {
        item[key] = privateField(key) && value != null ? '••••••' : clean(value, depth + 1);
      }
    }
    return item;
  }
  try {
    // Serialize only the filtered tree. Reusing the source could restore an
    // earlier occurrence of a duplicate key that the parser had discarded.
    const parsed = JSON.parse(raw, (key, value, context) =>
      typeof value === 'number' && context?.source && JSON.rawJSON ? JSON.rawJSON(context.source) : value);
    const text = JSON.stringify(clean(parsed, 0), null, 2);
    return text.length <= 65536 ? text.replaceAll(privateMarker, '••••••') : '内容较长，已省略 JSON 预览。';
  } catch {
    return '仅展示有效的 JSON 内容。';
  }
}

function requestMetadata(req, project) {
  const path = (req.url || '').split(/[?#]/)[0].replace(/[\r\n]/g, ' ');
  const endpoint = path.includes('@') ? '已隐藏含身份信息的地址' : path || '尚未设置路径';
  const fields = ['query', 'headers'];
  if (['multipart', 'form'].includes(req.body_kind)) fields.push('form');
  const groups = fields.map(name => {
    const rows = tableRows(req, name)
      .filter(r => r.enabled && r.key && !privateField(r.key) && !masked(name, r)
        && !(name === 'query' && r.key.toLowerCase() === 'key'))
      .map(({ key, description }) => [key, description || '—']);
    return [name, rows];
  }).filter(([, rows]) => rows.length);
  const body = req.body_kind && req.body_kind !== 'none'
    ? (Object.hasOwn(bodyKinds, req.body_kind) ? bodyKinds[req.body_kind] : req.body_kind) : '';
  const contract = contractDocument(req, project);
  const sample = req.example?.trim() && contract.hideExample
    ? '结构中含敏感字段或无法安全解析的约束，已隐藏响应示例。' : sampleBlock(req.example);
  return { method: (req.method || 'GET').replace(/[\r\n]/g, ' '), endpoint, groups, body, sample, contract,
    description: req.description?.trim() || '' };
}

export function requestPreview(req, project = {}) {
  const { method, endpoint, groups, description, body, sample, contract } = requestMetadata(req, project);
  return `<div class="rq-route"><b>${esc(method)}</b><code>${esc(endpoint)}</code></div>
    ${description ? markdown(description) : '<p class="rq-note">暂无说明，可在设计页添加。</p>'}
    ${groups.map(([name, rows]) => `<h3>${tableNames[name]}</h3><dl>${rows.map(([key, note]) =>
      `<dt>${esc(key)}</dt><dd>${esc(note)}</dd>`).join('')}</dl>`).join('')}
    ${body ? `<h3>请求正文</h3>${esc(body)}` : ''}
    ${contract.html}
    ${sample ? `<h3>响应示例</h3><pre>${esc(sample)}</pre>` : ''}`;
}

function mdCell(value) {
  return value.replace(/[\r\n\t]/g, ' ').replace(/[\\`|*_[\]<>~]/g, '\\$&');
}

export function requestMarkdown(req, project = {}) {
  const { method, endpoint, groups, description, body, sample, contract } = requestMetadata(req, project);
  const lines = ['```http', method + ' ' + endpoint, '```', ''];
  if (description) lines.push(description.replaceAll('<', '&lt;'), '');
  if (body) lines.push('**请求正文** · ' + mdCell(body), '');
  if (groups.length) {
    lines.push('## 请求参数', '', '| 位置 | 名称 | 说明 |', '| --- | --- | --- |');
    const names = { query: 'Query', headers: 'Header', form: '表单' };
    for (const [name, rows] of groups) {
      for (const [key, note] of rows) lines.push(`| ${names[name]} | ${mdCell(key)} | ${mdCell(note)} |`);
    }
    lines.push('', '仅展示参数定义，已隐藏请求值及私密字段。', '');
  }
  if (contract.markdown) lines.push(contract.markdown);
  if (sample) lines.push('## 响应示例', '', '```json', sample, '```', '');
  return lines.join('\n');
}

function preview(ctx) {
  return `<article class="rq-doc"><h2>${esc(ctx.request.name || '未命名接口')}</h2>${requestPreview(ctx.request, ctx.project)}</article>`;
}

function settings(ctx) {
  return `<div class="rq-settings">
    <label class="rq-field"><span>请求超时</span>${input(ctx, 'timeout_ms', '请求超时', '30000', 'number', 'min="0" max="30000"')}
      <small>ms · 0 使用默认值，最长 30 秒</small></label>
    <div class="rq-field"><span>执行范围</span><div>${ctx.origins?.length ?
      ctx.origins.map(origin => `<code>${esc(origin)}</code>`).join(' ') :
      '管理员尚未配置允许访问的线上地址。'}</div></div>
    <div class="rq-field"><span>连接策略</span>校验 HTTPS 证书，不跟随重定向，不读取本地文件。</div>
  </div>`;
}

function currentPanel(ctx, query, paths) {
  const tab = ctx.editor.tab || 'query';
  if (ctx.editor.mode === 'doc') return preview(ctx);
  if (ctx.editor.mode === 'design') return design(ctx);
  if (tab === 'body') return bodyPanel(ctx);
  if (tab === 'auth') return authPanel(ctx);
  if (tab === 'rules') return rulesPanel(ctx);
  if (tab === 'settings') return settings(ctx);
  return tab === 'query' ? pathBar(ctx, paths ?? pathParameters(ctx.request)) + editorTable(ctx, tab, query) : editorTable(ctx, tab);
}

export function renderRequest(ctx) {
  const { request: req, readonly: ro, running } = ctx;
  const mode = ctx.editor.mode || 'debug', tab = ctx.editor.tab || 'query';
  const query = readQuery(req), method = req.method || 'GET';
  const list = methods.includes(method) ? methods : [...methods, method];
  const paths = mode === 'debug' ? pathParameters(req) : [];
  const counts = { query: query.length + paths.length, headers: req.headers?.length, cookies: req.cookies?.length, pre: req.pre?.length, rules: (req.rules?.length || 0) + Number(!!req.validate_response) };
  return `<section class="rq" aria-label="请求编辑器">
    <div class="rq-mode-bar">${choices('mode', modes, mode)}
      <span class="rq-divider"></span>${icon(req.quick ? 'bolt' : 'api', 14)}
      ${mode === 'debug' ? input(ctx, 'name', '接口名称', req.quick ? '未命名快捷请求' : '未命名接口') : `<span class="truncate">${esc(req.name || '未命名接口')}</span>`}
      <span class="spacer"></span>
      ${ro ? `<small>${ctx.canRun ? '可执行' : '只读'}</small>` : ''}
    </div>
    ${mode === 'doc' ? '' : `<div class="rq-address">
      <div class="rq-location">
        <select aria-label="请求方法" data-field="method" data-method="${esc(method)}"${disabled(ro)}>
          ${options(list.map(m => [m, m]), method)}
        </select>
        ${input(ctx, 'url', '请求地址', '输入线上请求地址或粘贴 cURL 命令')}
      </div>
      <button class="btn primary" data-send title="${running ? '停止等待' : '通过服务端访问允许的线上地址'}"${disabled(!ctx.canRun && !running)}>
        ${icon(running ? 'stop' : 'send', 16)}${running ? '停止' : '发送'}
      </button>
      <button class="btn" data-save${disabled(ro)}>${icon('save', 16)}保存</button>
    </div>`}
    ${mode === 'debug' ? `<nav class="rq-tabs" aria-label="请求选项">
      ${Object.entries(tabs).map(([key, label]) =>
        `<button data-rq-tab="${key}" aria-pressed="${key === tab}">${label}<small>${counts[key] || ''}</small></button>`).join('')}
    </nav>` : ''}
    <div class="rq-panel">${currentPanel(ctx, query, paths)}</div>
  </section>`;
}


function editRule(rule, field, value) {
  if (field === 'source') {
    rule.path = value === 'json' ? '$.' : '';
    if (!supported(value, rule.op)) rule.op = 'eq';
    if (rule.op !== 'capture') {
      rule.expected = value === 'status' ? '200' : value === 'time' ? '1000' : '';
    }
  } else if (field === 'op') {
    if (value === 'capture' || value === 'exists' || rule.op === 'capture') rule.expected = '';
    if (value !== 'capture') rule.capture = '';
  }
  rule[field] = value;
}

function bulkDialog(root, name, rows, apply) {
  const dialog = document.createElement('dialog');
  dialog.className = 'rq-bulk';
  dialog.setAttribute('aria-label', '批量编辑');
  dialog.innerHTML = `<form method="dialog" class="col">
    <strong>批量编辑 · ${tableNames[name]}</strong>
    <span class="muted">每行填写「名称: 值」，行首加「# 」表示禁用。</span>
    <textarea rows="12" autofocus class="mono" aria-label="批量编辑内容" ${auto}></textarea>
    <div class="row"><output role="alert"></output><span class="spacer"></span>
      <button type="button" class="btn">取消</button>
      <button type="submit" class="btn primary">应用</button>
    </div></form>`;
  const text = dialog.querySelector('textarea');
  text.value = bulkText(name, rows);
  dialog.querySelector('button').onclick = () => dialog.close();
  dialog.querySelector('form').onsubmit = event => {
    event.preventDefault();
    try {
      apply(bulkRows(name, rows, text.value));
      dialog.close();
    } catch (error) {
      dialog.querySelector('output').textContent = error instanceof SyntaxError ? '名称的引号格式有误' : error.message;
    }
  };
  dialog.onclose = () => dialog.remove();
  root.append(dialog);
  dialog.showModal();
}

// The menu belongs to the editor, so replacing a tab also discards its
// listeners and any open popover. Keep focus and selection on the input.
function mountCompletions(view, ctx) {
  const doc = view.ownerDocument;
  let menu, field, value, caret, items, active, composing, accepting, canvas;
  const eligible = el => !ctx.readonly && el.isConnected !== false && !el.readOnly && el.type !== 'password' &&
    (['url', 'body'].includes(el.dataset.field) || el.dataset.cell === 'value' || el.dataset.rule === 'expected');
  function close() {
    if (!menu) return;
    for (const attr of ['aria-autocomplete', 'aria-controls', 'aria-activedescendant']) field.removeAttribute(attr);
    menu.remove();
    menu = field = items = value = null;
  }
  function highlight(index) {
    if (index === active) return;
    if (active != null) menu.children[active].setAttribute('aria-selected', 'false');
    active = (index + items.length) % items.length;
    const option = menu.children[active];
    field.setAttribute('aria-activedescendant', option.id);
    option.setAttribute('aria-selected', 'true');
    if (option.offsetTop < menu.scrollTop) menu.scrollTop = option.offsetTop;
    const bottom = option.offsetTop + option.offsetHeight;
    if (bottom > menu.scrollTop + menu.clientHeight) menu.scrollTop = bottom - menu.clientHeight;
  }
  function accept(index) {
    if (!menu || !eligible(field) || field.value !== value ||
        field.selectionStart !== caret || field.selectionEnd !== caret) return close();
    const el = field, { text, start, end, selectStart = start + text.length, selectEnd = selectStart } = items[index];
    close();
    el.setRangeText(text, start, end);
    el.setSelectionRange(selectStart, selectEnd);
    accepting = true;
    try {
      // Go through the same URL / table / dirty path as a typed edit.
      el.dispatchEvent(new Event('input', { bubbles: true }));
    } finally { accepting = false; }
  }
  function position() {
    const { innerHeight, innerWidth } = doc.defaultView;
    const rect = field.getBoundingClientRect(), style = doc.defaultView.getComputedStyle(field);
    const line = parseFloat(style.lineHeight) || 20;
    const before = value.slice(0, caret), last = before.slice(before.lastIndexOf('\n') + 1);
    canvas ??= doc.createElement('canvas').getContext('2d');
    if (canvas) canvas.font = style.font;
    const width = canvas?.measureText(last).width || 0;
    const x = rect.left + parseFloat(style.paddingLeft) + width - field.scrollLeft;
    const y = field.tagName === 'TEXTAREA'
      ? rect.top + parseFloat(style.paddingTop) + before.split('\n').length * line - field.scrollTop
      : rect.bottom;
    const anchor = Math.min(rect.bottom, Math.max(rect.top + line, y));
    const top = anchor + menu.offsetHeight + 12 < innerHeight ? anchor + 4 : anchor - line - menu.offsetHeight - 4;
    menu.style.left = Math.max(8, Math.min(x, rect.right - 30, innerWidth - menu.offsetWidth - 8)) + 'px';
    menu.style.top = Math.max(8, Math.min(top, innerHeight - menu.offsetHeight - 8)) + 'px';
  }
  function open(el, manual = true) {
    close();
    if (composing || accepting || !eligible(el) || !Number.isInteger(el.selectionStart)) return;
    if (el.selectionStart !== el.selectionEnd) {
      if (manual) ctx.toast('请先将光标放在要补全的位置');
      return;
    }
    const json = el.dataset.field === 'body' && ctx.request.body_kind === 'json';
    const preRow = el.dataset.cell === 'value' && el.closest('[data-table=pre]') && el.closest('[data-index]');
    // Pre-request assignments only see earlier rows, even while editing a duplicate key.
    const request = preRow ? { pre: ctx.request.pre.slice(0, Number(preRow.dataset.index)) } : ctx.request;
    items = suggestions({ value: el.value, caret: el.selectionStart, request, project: ctx.project, json, manual });
    if (!items.length) {
      if (manual) ctx.toast('当前位置没有可补全的内容');
      return;
    }
    field = el;
    value = el.value;
    caret = el.selectionStart;
    active = null;
    menu = doc.createElement('div');
    menu.id = 'rq-completions';
    menu.className = 'rq-completions';
    menu.setAttribute('popover', 'manual');
    menu.setAttribute('role', 'listbox');
    menu.setAttribute('aria-label', '补全建议');
    menu.innerHTML = items.map(({ label, detail }, i) =>
      '<div role="option" id="rq-option-' + i + '" data-choice="' + i + '" aria-selected="false">' +
      '<code>' + esc(label) + '</code><span>' + esc(detail) + '</span></div>').join('');
    field.setAttribute('aria-controls', menu.id);
    field.setAttribute('aria-autocomplete', 'list');
    const choice = event => event.target.closest('[data-choice]')?.dataset.choice;
    menu.onpointerdown = event => { if (choice(event) != null) event.preventDefault(); };
    menu.onpointermove = event => { if (choice(event) != null) highlight(Number(choice(event))); };
    menu.onclick = event => { if (choice(event) != null) accept(Number(choice(event))); };
    view.append(menu);
    menu.showPopover?.();
    position();
    highlight(0);
  }
  view.addEventListener?.('compositionstart', () => { composing = true; close(); });
  view.addEventListener?.('compositionend', event => { composing = false; open(event.target, false); });
  view.addEventListener?.('focusout', () => { composing = false; close(); });
  view.onpointerdown = event => { if (!menu?.contains(event.target)) close(); };
  view.addEventListener?.('scroll', event => {
    if (event.target !== menu && event.target !== field) close();
  }, true);
  // Capture Enter before the URL's send handler.
  view.addEventListener?.('keydown', event => {
    if (composing || event.isComposing || event.keyCode === 229) {
      if (event.key === 'Enter') event.stopPropagation();
      return;
    }
    if (event.ctrlKey && event.code === 'Space' && eligible(event.target)) {
      event.preventDefault();
      event.stopPropagation();
      return open(event.target);
    }
    if (!menu || event.target !== field) return;
    const { key } = event;
    if (event.altKey || event.shiftKey || event.ctrlKey || event.metaKey ||
        !['Escape', 'ArrowDown', 'ArrowUp', 'Tab', 'Enter'].includes(key)) return close();
    event.preventDefault();
    event.stopPropagation();
    if (key === 'Escape') close();
    else if (key === 'ArrowDown' || key === 'ArrowUp') highlight(active + (key === 'ArrowDown' ? 1 : -1));
    else accept(active);
  }, true);
  return { open, close };
}

export function mountRequest(root, ctx) {
  const { request: req, editor: ui, readonly: ro } = ctx;
  const view = root.querySelector('.rq');
  const panel = view.querySelector('.rq-panel');
  const url = view.querySelector('[data-field=url]');
  const completion = !ro && mountCompletions(view, ctx);
  let query = readQuery(req), previewFrame;
  const validation = { body: 0, example: 0 };
  const send = () => {
    if (!ctx.canRun || ctx.running) return;
    if (req.url.trim()) ui.mode = 'debug';
    ctx.send();
  };
  const activeTable = () => panel.querySelector('[data-table]')?.dataset.table;
  const getRows = name => name === 'query' ? query : (req[name] ??= []);
  const refresh = (reset = false, paths) => {
    if (completion) completion.close();
    validation.body++;
    validation.example++;
    const top = panel.scrollTop;
    const scroll = ui.mode === 'design' ? ['.rq-design', '[data-live]'].map(selector =>
      [selector, panel.querySelector(selector)?.scrollTop]) : [];
    panel.innerHTML = currentPanel(ctx, query, paths);
    panel.scrollTop = reset ? 0 : top;
    if (!reset) for (const [selector, offset] of scroll) {
      if (offset) panel.querySelector(selector).scrollTop = offset;
    }
  };
  const selectTab = (tab, limit = 100) => {
    ui.tab = tab;
    ui.limit = limit;
    view.querySelectorAll('[data-rq-tab]').forEach(b => b.setAttribute('aria-pressed', String(b.dataset.rqTab === tab)));
    refresh(true);
  };
  const updateBadge = (name, count) => {
    const badge = view.querySelector(`[data-rq-tab="${name}"] small`);
    if (name === 'rules' && req.validate_response) count++;
    if (badge) badge.textContent = count || '';
  };
  const commitRows = (name, rows) => {
    if (name === 'query') {
      query = rows;
      writeQuery(req, rows);
      url.value = req.url;
    } else req[name] = rows;
    const all = panel.querySelector('[data-all]');
    if (all) {
      all.disabled = !rows.length;
      all.checked = !!rows.length && rows.every(r => r.enabled);
    }
    updateBadge(name, rows.length + (name === 'query' ? pathParameters(req).length : 0));
    ctx.dirty();
  };

  if (url && !ro) {
    url.onkeydown = event => {
      if (event.key === 'Enter' && !event.defaultPrevented && !event.isComposing && event.keyCode !== 229 && !event.ctrlKey && !event.metaKey) {
        event.preventDefault();
        send();
      }
    };
    url.onpaste = event => {
      const text = event.clipboardData?.getData('text/plain')?.trim();
      if (text && /^curl\s/i.test(text) && ctx.importCurl) {
        event.preventDefault();
        ctx.importCurl(text);
      }
    };
  }

  function updateDesign(field) {
    if (ui.mode !== 'design') return;
    if (field === 'name') {
      const title = view.querySelector('.rq-mode-bar .truncate');
      if (title) title.textContent = req.name || '未命名接口';
    }
    if (['request_schema', 'body', 'schema', 'example'].includes(field)) {
      const part = field === 'schema' || field === 'example' ? 'example' : 'body';
      validation[part]++;
      const status = panel.querySelector(`[data-${part}-status]`);
      const button = panel.querySelector(`[data-validate-${part}]`);
      if (status) status.textContent = '';
      if (button) button.disabled = false;
    }
    if (Object.hasOwn(schemaLabels, field)) {
      const name = linkedModel(req[field], ctx.project.models || {});
      const select = panel.querySelector(`[data-model="${field}"]`);
      const note = panel.querySelector(`[data-linked="${field}"]`);
      if (select) select.value = name;
      if (note) note.hidden = !name;
    }
    // Only replace the preview. Repainting the form would discard the input
    // method's pending text, selection and the current textarea scroll offset.
    if (previewFrame != null) return;
    const paint = () => {
      previewFrame = null;
      const live = panel.querySelector('[data-live]');
      if (live && view.isConnected !== false && ctx.request === req) live.innerHTML = preview(ctx);
    };
    const win = view.ownerDocument?.defaultView;
    if (win?.requestAnimationFrame) previewFrame = win.requestAnimationFrame(paint);
    else paint();
  }

  async function validateSample(button) {
    const request = 'validateBody' in button.dataset;
    const part = request ? 'body' : 'example', field = request ? 'request_schema' : 'schema';
    const output = panel.querySelector(`[data-${part}-status]`);
    if (!output || ctx.readonly || ctx.request !== req) return;
    const schema = req[field], body = req[part], version = ctx.meta?.version, id = ctx.cloudId;
    const ticket = ++validation[part];
    const show = (state, text) => {
      output.dataset.state = state;
      output.textContent = text;
      button.disabled = state === 'pending';
    };
    if (!schema?.trim()) return show('error', '请先填写' + schemaLabels[field] + '或关联数据模型。');
    if (!id || !Number.isInteger(version)) return show('error', '请先刷新项目版本。');
    if (request) {
      const problem = bodyValidationProblem(req, ctx.project);
      if (problem) return show('error', problem);
      if (!confirm('将当前请求结构和 JSON 正文提交给协作服务校验。请确认内容已脱敏。校验不会请求目标接口，也不会保存正文。')) return;
    } else if (!body?.trim()) return show('error', '请先填写 JSON 响应示例。');
    show('pending', request ? '正在校验正文…' : '正在校验示例…');
    const current = () => ticket === validation[part] && view.isConnected !== false && ctx.request === req &&
      !ctx.readonly && ctx.cloudId === id && ctx.meta?.version === version && req[field] === schema && req[part] === body;
    try {
      const result = await ctx.api(`/api/projects/${encodeURIComponent(id)}/validate-schema`, {
        method: 'POST', body: { version, schema, body },
      });
      if (current()) show(result.valid ? 'valid' : 'error', request && result.valid ? '请求正文符合结构' : result.message);
    } catch (error) {
      if (current()) show('error', error?.status === 409 ? '项目已更新，请刷新项目后重新校验。'
        : error?.status === 403 ? '仅项目编辑者能校验。' : '校验未完成，请检查内容大小和服务连接。');
    } finally {
      if (ticket === validation[part] && !current()) show('', '');
    }
  }

  function edit(target) {
    if (ro) return;
    const { field, rule, cell } = target.dataset;
    const line = target.closest('[data-index]');
    const index = Number(line?.dataset.index);
    const table = activeTable();
    if (field) {
      if (field === 'url' && req.url && req.url !== target.value) {
        let changed = false;
        for (const row of req.headers || []) {
          if (row.enabled && headerIs(row, 'mcp-session-id')) {
            row.enabled = false;
            changed = true;
          }
        }
        if (changed) {
          if (table === 'headers') refresh();
          ctx.toast('地址已变更，已停用原 MCP 会话头');
        }
      }
      if (field === 'quick') req.quick = target.value === 'true';
      else if (field === 'validate_response') req.validate_response = target.checked;
      else if (target.type === 'number') {
        req[field] = Math.max(0, Math.min(Number(target.max), Math.floor(Number(target.value) || 0)));
      } else req[field] = target.value;
      if (field === 'url') {
        query = readQuery(req);
        req.query_state = queryState(query);
        const paths = pathParameters(req);
        updateBadge('query', query.length + paths.length);
        if (table === 'query') refresh(false, paths);
      } else if (field === 'method') {
        target.dataset.method = req.method;
      } else if (field === 'module_id') {
        req.folder = '';
        refresh();
      }
    } else if (rule) {
      editRule(req.rules[index], rule, target.value);
      if (target.tagName === 'SELECT') refresh();
    } else if (target.hasAttribute('data-model')) {
      const key = target.dataset.model, name = target.value, models = ctx.project.models || {};
      if (!Object.hasOwn(schemaLabels, key) || !name || !Object.hasOwn(models, name)) return;
      const linked = linkedModel(req[key], models);
      if (linked === name) return;
      if (req[key]?.trim() && !confirm(`使用模型「${name}」替换当前${schemaLabels[key]}？${!linked ? '原结构将被覆盖。' : ''}`)) {
        target.value = linked;
        return;
      }
      const pointer = name.replaceAll('~', '~0').replaceAll('/', '~1');
      req[key] = JSON.stringify({ $ref: '#/components/schemas/' + pointer }, null, 2);
      refresh();
    } else if (table) {
      const rows = getRows(table);
      if (target.hasAttribute('data-all')) {
        for (const row of rows) row.enabled = target.checked;
        refresh();
      } else if (target.hasAttribute('data-toggle')) {
        rows[index].enabled = target.checked;
      } else if (cell) {
        if (index === rows.length) {
          rows.push(newRow());
          line.dataset.placeholder = 'false';
          line.insertAdjacentHTML('afterend', tableRow(ctx, table, newRow(), rows.length, true));
        }
        rows[index][cell] = target.value;
        if (cell === 'key') {
          line.querySelector('[data-cell=value]').type = masked(table, rows[index]) ? 'password' : 'text';
        }
      } else return;
      commitRows(table, rows);
      return;
    } else return;
    if (field) updateDesign(field);
    ctx.dirty();
  }

  view.oninput = event => {
    const { target } = event;
    if (target.tagName === 'SELECT' || target.type === 'checkbox') return;
    edit(target);
    if (completion && !event.isComposing) completion.open(target, false);
  };
  view.onchange = ({ target }) => {
    if (target.tagName === 'SELECT' || target.type === 'checkbox') edit(target);
    if (!ro && target.type === 'number') target.value = req[target.dataset.field];
    if (!ro && ['method', 'body'].includes(target.dataset.field)) {
      const assist = panel.querySelector('[data-assist]');
      if (assist) {
        const fields = protocolFields(req);
        if (assist.firstElementChild?.dataset.protocol !== fields?.kind) assist.innerHTML = protocolButton(fields);
      }
    }
  };
  view.onclick = event => {
    const button = event.target.closest('button');
    if (!button || button.disabled) return;
    const d = button.dataset;
    if (d.mode) {
      ui.mode = d.mode;
      ctx.redraw();
      return;
    }
    if (d.rqTab) return selectTab(d.rqTab);
    if ('more' in d) {
      ui.limit = (ui.limit || 100) + 100;
      refresh();
      return;
    }
    if ('send' in d) {
      if (ctx.running) ctx.cancel();
      else send();
      return;
    }
    if (ro) return;
    const name = activeTable();
    if ('path' in d) {
      const entry = pathParameters(req)[Number(d.path)];
      if (!entry) return;
      let index = entry.index;
      if (index == null) {
        const rows = getRows('pre');
        if (rows.length >= 64) return ctx.toast('前置变量已达上限', 'error');
        index = rows.length;
        rows.push({ ...newRow(entry.key), enabled: false });
        updateBadge('pre', rows.length);
        ctx.dirty();
        ctx.toast('已添加停用的变量，填写后勾选启用');
      }
      selectTab('pre', Math.max(100, index + 1));
      panel.querySelector('[data-index="' + index + '"] [data-cell=value]')?.focus();
      return;
    }
    if ('complete' in d) {
      const body = panel.querySelector('[data-field=body]');
      body.focus();
      if (!body.selectionEnd && body.value.trimStart().startsWith('{') && body.value.trimEnd().endsWith('}')) {
        body.setSelectionRange(body.value.length, body.value.length);
      }
      return completion.open(body);
    }
    if ('validateExample' in d || 'validateBody' in d) return validateSample(button);
    if ('visual' in d || 'detach' in d) {
      const field = d.visual ?? d.detach;
      if (!Object.hasOwn(schemaLabels, field)) return;
      const models = ctx.project.models || {}, source = req[field] || '';
      const name = linkedModel(source, models);
      const apply = text => {
        if (!view.isConnected || ctx.request !== req || ctx.readonly || (req[field] || '') !== source) {
          throw new Error('接口已变更，请重新打开编辑器');
        }
        req[field] = text;
        ctx.dirty();
        refresh();
      };
      if (name && !confirm(`复制「${name}」到当前${schemaLabels[field]}？应用副本后将解除关联，原模型不会被修改。`)) return;
      const draft = name ? JSON.stringify(models[name], null, 2) : source;
      if ('detach' in d) return name && apply(draft);
      const request = field === 'request_schema';
      return openSchema({
        source: draft, title: schemaLabels[field], readonly: ro, apply,
        example: (request ? req.body_kind === 'json' && req.body : req.example) || '',
        exampleLabel: request ? '请求正文' : '响应示例',
      });
    }
    if ('focusKey' in d) return button.closest('[data-index]').querySelector('[data-cell=key]').focus();
    if ('protocol' in d) {
      const current = protocolFields(req);
      if (!current) return ctx.toast('请先检查请求方法和 JSON 消息结构', 'error');
      return protocolDialog(current, fields => {
        if (ctx.request !== req || ctx.readonly) throw new Error('请求已变更，请重新打开编辑器');
        Object.assign(req, protocolPatch(req, fields));
        ctx.dirty();
        if (!root.isConnected) return ctx.redraw();
        updateBadge('headers', req.headers?.length || 0);
        refresh();
      });
    }
    if ('save' in d) return ctx.saveRequest();
    if ('batch' in d) {
      return bulkDialog(root, name, getRows(name), rows => {
        commitRows(name, rows);
        refresh();
      });
    }
    if ('remove' in d) {
      const key = name || 'rules';
      const rows = getRows(key);
      rows.splice(Number(button.closest('[data-index]').dataset.index), 1);
      commitRows(key, rows);
    } else if (d.add) {
      const capture = d.add === 'capture';
      (req.rules ??= []).push({
        source: capture ? 'json' : 'status', path: capture ? '$.' : '',
        op: capture ? 'capture' : 'eq', expected: capture ? '' : '200', capture: ''
      });
      updateBadge('rules', req.rules.length);
      ctx.dirty();
    } else if (d.body && d.body !== req.body_kind) {
      if (req.body_kind === 'binary') req.body = '';
      req.body_kind = d.body;
      ctx.dirty();
    } else if (d.auth && d.auth !== req.auth_kind) {
      req.auth_kind = d.auth;
      req.auth_key = d.auth === 'api-key' ? 'X-API-Key' : '';
      req.auth_value = '';
      ctx.dirty();
    } else if ('format' in d) {
      try { req.body = formatJson(req.body); }
      catch (error) { return ctx.toast(error.message, 'error'); }
      ctx.dirty();
    } else return;
    refresh();
    if (d.add) panel.scrollTop = panel.scrollHeight;
  };
}
