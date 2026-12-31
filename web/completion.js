import { modelName } from './contract-doc.js';
import { parseSchema } from './schema.js';

// Keep offsets in UTF-16 code units, as used by selectionStart and setRangeText.
// Never send a document elsewhere or use response samples as request schemas.
const limit = 30;
const privateMarker = '{{__APIKIT_PRIVATE__}}';
const identifier = /^[\p{L}\p{M}\p{N}_$.-]{1,64}$/u;
const hidden = /(?:apiKey|privateKey|accessKey|secretKey|authKey|password|passwd|token|secret|sessionId|authorization|signature|securityKey|subscriptionKey|cookie|sessionKey|密码|密钥|令牌)$/i;

function visible(name) {
  if (!identifier.test(name) || /^(?:__|sk-|ghp_|github_pat_|eyJ)/i.test(name)) return false;
  return name.split('.').every(part => {
    const key = part.replace(/[-_]/g, '');
    return !hidden.test(key)
      && !/^(?:auth|pass|pwd|passphrase|credentials?|session|sid|jwt|bearer|csrf|xsrf|constructor|prototype)$/i.test(key);
  });
}

function variables(request, start, end, prefix = '') {
  const rows = request.pre;
  if (!Array.isArray(rows) || rows.length > 512) return [];
  const keys = new Map();
  for (const row of rows) {
    if (!row?.enabled || typeof row.key !== 'string') continue;
    const name = row.key.trim();
    if (!visible(name) || !name.toLowerCase().startsWith(prefix)) continue;
    // A duplicate assignment marked private must not be reintroduced by a public one.
    const masked = row.secret || row.file || (typeof row.value === 'string' && row.value.includes(privateMarker));
    keys.set(name, !masked && keys.get(name) !== false);
  }
  const items = [];
  for (const [name, allowed] of keys) {
    if (!allowed) continue;
    const text = '{{' + name + '}}';
    items.push({ label: text, detail: '前置变量', start, end, text });
    if (items.length === limit) break;
  }
  return items;
}

// Skip complete quoted strings, escapes and unquoted variable references before
// interpreting punctuation. An unfinished token is valid only at the caret.
function *scan(value, at = 0) {
  while (at < value.length) {
    const start = at, c = value[at++];
    if (/\s/.test(c)) continue;
    if ('{}[],:'.includes(c) && !(c === '{' && value[at] === '{')) {
      yield { kind: c, start, end: at };
      continue;
    }
    if (c === '"') {
      let closed = false;
      while (at < value.length) {
        const ch = value[at++];
        if (ch === '"') { closed = true; break; }
        if (ch === '\\') at = Math.min(at + 1, value.length);
        if (ch === '\n' || ch === '\r') break;
      }
      yield { kind: 'string', start, end: at, closed };
    } else if (c === '{') {
      const close = value.indexOf('}}', at + 1);
      at = close < 0 ? value.length : close + 2;
      yield { kind: 'variable', start, end: at, closed: close >= 0 };
    } else {
      while (at < value.length && !/[\s{}[\],:"]/.test(value[at])) at++;
      yield { kind: 'word', start, end: at };
    }
  }
}

// Track the grammatical slot, object path and keys preceding this property.
// A null path component means an arbitrary array element, not a numeric index.
function context(value, caret) {
  const stack = [{ kind: 'root', expect: 'value' }];
  for (const token of scan(value)) {
    const { kind, start, end, closed } = token;
    if (end > caret || (end === caret && (closed === false || kind === 'word'))) {
      return { stack, token: start < caret ? token : null };
    }
    const top = stack.at(-1);
    if (closed === false) return;
    if ((kind === '{' || kind === '[') && top.expect === 'value') {
      if (stack.length > 128) return;
      top.expect = 'end';
      stack.push(kind === '{' ? { kind, expect: 'key', keys: new Set() } : { kind, expect: 'value', key: null });
    } else if (top.kind === '{' && kind === '}' && ['key', 'end'].includes(top.expect)
      || top.kind === '[' && kind === ']' && ['value', 'end'].includes(top.expect)) {
      stack.pop();
    } else if (kind === ',' && top.expect === 'end' && top.kind !== 'root') {
      top.expect = top.kind === '{' ? 'key' : 'value';
    } else if (kind === 'string' && top.expect === 'key') {
      top.key = JSON.parse(value.slice(start, end));
      top.keys.add(top.key);
      top.expect = 'colon';
    } else if (kind === ':' && top.expect === 'colon') {
      top.expect = 'value';
    } else if (['string', 'variable', 'word'].includes(kind) && top.expect === 'value') {
      top.expect = 'end';
    } else return;
  }
  return { stack };
}

function remainingKeys(value, at, keys) {
  let depth = 0;
  for (const { kind, start, end, closed } of scan(value, at)) {
    if (kind === '[' || kind === '{') depth++;
    if ((kind === ']' || kind === '}') && --depth < 0) break;
    if (!depth && kind === 'string' && closed && /^\s*:/.test(value.slice(end))) {
      keys.add(JSON.parse(value.slice(start, end)));
    }
  }
}

// Only look at object property names in the matching branch. Limit both source
// bytes and fan-out so a large project never needs a complete index on keypress.
function *objects(node, path, i = 0) {
  if (!node || typeof node !== 'object') return;
  if (i === path.length) {
    if (!Array.isArray(node)) yield node;
  } else if (path[i] === null && Array.isArray(node)) {
    for (let n = 0; n < Math.min(node.length, 24); n++) yield* objects(node[n], path, i + 1);
  } else if (!Array.isArray(node) && path[i] !== null && Object.hasOwn(node, path[i])) {
    yield* objects(node[path[i]], path, i + 1);
  }
}

const templates = [
  ['string', '""', '字符串'], ['object', '{}', '对象'], ['array', '[]', '数组'],
  ['number', '0', '数字'], ['boolean', 'true', '布尔值'], ['boolean', 'false', '布尔值'], ['null', 'null', '空值'],
];
const template = type => templates.find(([kind]) => kind === (type === 'integer' ? 'number' : type));
const hiddenModel = node => node?.readOnly === true || node?.writeOnly === true ||
  (typeof node?.format === 'string' && /^password$/i.test(node.format));
const hasBinding = request => typeof request.request_schema === 'string' && /\S/.test(request.request_schema);
const parsedSchemas = new WeakMap();

// Cache only the inline structure. Resolve references against the live project
// on each keystroke so a changed model never needs a request edit to refresh.
function requestSchema(request) {
  const source = request.request_schema;
  if (source.length > 256 * 1024) return null;
  const previous = parsedSchemas.get(request);
  if (previous?.source === source) return previous.root;
  let root;
  try { root = parseSchema(source); } catch { root = null; }
  parsedSchemas.set(request, { source, root });
  return root;
}

// A cycle without advancing the body path is ambiguous. A recursive tree is
// fine because every properties/items step starts a fresh chain.
function resolve(node, models) {
  const seen = new Set();
  while (node && typeof node === 'object' && !Array.isArray(node) && !hiddenModel(node)) {
    if (!Object.hasOwn(node, '$ref')) return node;
    const name = modelName(node.$ref);
    if (!name || seen.size >= 16 || seen.has(name) || !Object.hasOwn(models || {}, name)) return null;
    seen.add(name);
    node = models[name];
  }
  return null;
}

function modelTemplate(node) {
  let type = node?.type;
  if (Array.isArray(type)) type = type.find(t => typeof t === 'string' && t !== 'null') ?? type[0];
  return template(type ?? (node?.properties ? 'object' : node?.items ? 'array' : null));
}

function childSchema(node, part) {
  if (part === null) return node?.items;
  return Object.hasOwn(node?.properties || {}, part) ? node.properties[part] : null;
}

// A model contributes only field names and JSON types. Never use examples,
// descriptions, defaults, enums or references as request data.
function modelNodes(project, request, path) {
  if (path.some(k => k !== null && !visible(k))) return null;
  if (hasBinding(request)) {
    let node = resolve(requestSchema(request), project?.models);
    for (const part of path) {
      if (!node) return null;
      node = resolve(childSchema(node, part), project?.models);
    }
    return node ? [node] : null;
  }
  const nodes = [], modules = project?.model_modules || {};
  let count = 0;
  for (const name in project?.models) {
    if (!Object.hasOwn(project.models, name)) continue;
    const module = Object.hasOwn(modules, name) ? modules[name] : '';
    if (module !== (request.module_id ?? '')) continue;
    if (++count > 64) break;
    let node = project.models[name];
    for (const part of path) {
      if (hiddenModel(node)) return null;
      node = childSchema(node, part);
      if (!node) break;
    }
    if (hiddenModel(node)) return null;
    if (node && typeof node === 'object') nodes.push(node);
  }
  return nodes;
}

function names(project, request, path, keys, prefix) {
  const results = [], nodes = modelNodes(project, request, path);
  if (!nodes) return results;
  const bound = hasBinding(request);
  const fields = new Map();
  for (const { properties } of nodes) {
    if (!properties || typeof properties !== 'object' || Array.isArray(properties)) continue;
    let count = 0;
    for (const key in properties) {
      if (!Object.hasOwn(properties, key)) continue;
      if (++count > 512) break;
      if (keys.has(key) || !visible(key) || !key.toLowerCase().startsWith(prefix)) continue;
      const spec = bound ? resolve(properties[key], project?.models) : properties[key];
      // A restricted field in any matching model also suppresses saved-body hints.
      if (!spec || hiddenModel(spec)) keys.add(key);
      else if (!fields.has(key) && fields.size < limit) fields.set(key, modelTemplate(spec) || templates[0]);
    }
  }
  for (const [key, model] of fields) {
    if (keys.has(key)) continue;
    results.push({ key, model });
    keys.add(key);
  }
  if (bound) return !results.length && nodes[0].additionalProperties === false ? null : results;
  if (results.length === limit || !Array.isArray(project?.requests)) return results;
  let budget = 256 * 1024;
  for (const saved of project.requests.slice(0, 200)) {
    if (!saved || saved === request || saved.body_kind !== 'json' || saved.secret
      || (saved.module_id ?? '') !== (request.module_id ?? '')) continue;
    const text = saved.body;
    if (typeof text !== 'string' || !text || text.length > budget) continue;
    budget -= text.length;
    let data;
    try {
      // Leave quoted strings intact. Unquoted variables stand for one JSON value.
      data = JSON.parse(text.replace(/"(?:[^"\\]|\\.)*"|\{\{[^{}\r\n]+\}\}/g,
        item => item.startsWith('"') ? item : 'null'));
    } catch { continue; }
    for (const obj of objects(data, path)) {
      for (const key of Object.keys(obj)) {
        if (keys.has(key) || !visible(key) || !key.toLowerCase().startsWith(prefix)
          || (typeof obj[key] === 'string' && obj[key].includes(privateMarker))) continue;
        keys.add(key);
        results.push({ key });
        if (results.length === limit) return results;
      }
    }
  }
  return results;
}

function jsonItems(value, caret, project, request, manual) {
  const slot = context(value, caret);
  if (!slot) return [];
  const { stack, token } = slot, top = stack.at(-1);
  if (token?.kind === 'variable') return [];
  // A toolbar action on a complete object appends just inside its last brace.
  // Keep the original spelling, trailing whitespace and existing indentation.
  if (manual && caret === value.length && stack.length === 1 && top.expect === 'end'
      && value.trimStart().startsWith('{') && value.trimEnd().endsWith('}')) {
    const left = value.trimEnd().slice(0, -1), front = left.trimEnd();
    const comma = /[,{]$/.test(front) ? '' : ',';
    const indent = left.match(/\r?\n[ \t]+(?=")/)?.[0] ?? (left.includes('\r\n') ? '\r\n  ' : '\n  ');
    const before = comma + (left.includes('\n') ? indent : comma ? ' ' : '');
    const probe = front + before;
    return jsonItems(probe, probe.length, project, request, true)
      .map(item => ({ ...item, start: front.length, end: front.length, text: before + item.text }));
  }
  const start = token?.start ?? caret;
  const end = token?.closed === false ? caret : token?.end ?? caret;
  const next = value.slice(end).trimStart().charAt(0);
  const raw = value.slice(start, caret);
  if (top.expect === 'key') {
    if ((!manual && !token) || !['', ':', ',', '}'].includes(next)) return [];
    const prefix = (raw.startsWith('"') ? JSON.parse(raw + '"') : raw).toLowerCase();
    const path = stack.slice(1, -1).map(frame => frame.key);
    remainingKeys(value, end, top.keys);
    const keys = names(project, request, path, top.keys, prefix);
    if (!keys) return [];
    const source = hasBinding(request) ? '请求字段 · ' : '模型 · ';
    const placeholder = !keys.length && manual && !prefix && next !== ':' && !top.keys.has('key');
    if (placeholder) keys.push({ key: 'key' });
    return keys.map(({ key, model }) => {
      const literal = model?.[1] ?? '""';
      const text = JSON.stringify(key) + (next === ':' ? '' : ': ' + literal);
      const detail = model ? source + model[2] : placeholder ? '字段模板' : '同模块字段';
      const item = { label: placeholder ? '新字段' : key, detail, text, start, end };
      if (placeholder) return { ...item, selectStart: start + 1, selectEnd: start + 1 + key.length };
      if (next === ':') return item;
      const tail = start + text.length;
      if (model && literal.length === 2) return { ...item, selectStart: tail - 1, selectEnd: tail - 1 };
      return { ...item, selectStart: tail - literal.length, selectEnd: tail };
    });
  }
  if (top.expect !== 'value') return [];
  if (token?.kind === 'string') return manual ? variables(request, caret, caret) : [];
  if (!['', '}', ']', ','].includes(next) || (!manual && !token && !/:\s*$/.test(value.slice(0, caret)))) return [];
  const items = [];
  const literal = value.slice(start, end);
  const path = stack.slice(1).map(frame => frame.key);
  const first = modelTemplate(modelNodes(project, request, path)?.find(modelTemplate));
  for (const slot of templates) {
    const [, text, detail] = slot;
    if (literal && (text === literal || !text.startsWith(literal))) continue;
    const item = { label: text, detail, start, end, text };
    if (text.length === 2) item.selectStart = item.selectEnd = start + 1;
    if (slot === first) items.unshift(item);
    else items.push(item);
  }
  if (!token) items.push(...variables(request, caret, caret));
  return items.slice(0, limit);
}

function variableItems(value, caret, request, json) {
  const start = value.lastIndexOf('{{', caret - 2);
  if (start < 0 || start + 2 > caret || caret - start > 128) return;
  const half = value[caret - 1] === '}';
  const prefix = value.slice(start + 2, caret - Number(half)).trim().toLowerCase();
  if (prefix && !identifier.test(prefix)) return;
  const [, name, spaces, braces] = /^([\p{L}\p{M}\p{N}_$.-]*)([ \t]*)(\}{0,2})/u.exec(value.slice(caret));
  let end = caret;
  if (braces && !half) end += name.length + spaces.length + braces.length;
  if (half && value[caret] === '}') end++;
  if (json && braces.length + Number(half) === 1) {
    // In {"x":{{na|} the final brace belongs to the object. Inside a
    // string, array or top-level expression it belongs to the variable.
    const slot = context(value, start);
    if (!slot?.token && slot?.stack.at(-1).kind === '{') end--;
  }
  const items = variables(request, start, end, prefix);
  if (!half && !braces && name) {
    // An unfinished reference may precede ordinary text such as ".json".
    const full = prefix + name.toLowerCase();
    for (const item of items) {
      if (item.text.slice(2, -2).toLowerCase().startsWith(full)) item.end += name.length;
    }
  }
  return items;
}

export function suggestions({ value, caret, request = {}, project, json = false, manual = false }) {
  if (typeof value !== 'string' || value.length > 512 * 1024 || !Number.isInteger(caret)
    || caret < 0 || caret > value.length || !request) return [];
  if (/[\uD800-\uDBFF]/.test(value[caret - 1]) && /[\uDC00-\uDFFF]/.test(value[caret])) return [];
  try {
    const items = variableItems(value, caret, request, json);
    if (items) return items;
    if (!json) return manual ? variables(request, caret, caret) : [];
    return jsonItems(value, caret, project, request, manual);
  } catch (error) {
    if (error instanceof SyntaxError) return [];
    throw error;
  }
}
