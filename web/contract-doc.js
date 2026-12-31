import { esc } from './ui.js';
import { parseSchema } from './schema.js';

const encoder = new TextEncoder();
const within = (text, maxBytes) => text.length <= maxBytes && encoder.encode(text).length <= maxBytes;

// A project model occupies exactly one JSON Pointer segment. Slashes and
// tildes in the model name are encoded as ~1 and ~0, never as URL escapes.
export function modelName(ref) {
  const prefix = '#/components/schemas/';
  if (typeof ref !== 'string' || !ref.startsWith(prefix)) return null;
  const key = ref.slice(prefix.length);
  if (!within(key, 2048) || !key.trim() || /[\/\p{Cc}]|~(?![01])/u.test(key)) return null;
  return key.replaceAll('~1', '/').replaceAll('~0', '~');
}

export function privateField(key) {
  return key.split(/[.\[\]/\s:"']/).some(part => {
    const name = part.replace(/[-_]/g, '').toLowerCase();
    return /^(?:auth|passwd|pass|pwd|passphrase|credentials?|session|sid|jwt|bearer|csrf|xsrf|密码|密钥|令牌)$/.test(name)
      || /(?:apikey|privatekey|accesskey|secretkey|authkey|password|token|secret|sessionid|authorization|signature|securitykey|subscriptionkey|cookie|sessionkey)$/.test(name);
  });
}

const MASK = '••••••';
const kinds = new Set(['string', 'integer', 'number', 'boolean', 'array', 'object', 'null']);
const compound = ['$dynamicRef', '$recursiveRef', 'allOf', 'anyOf', 'oneOf', 'not', 'if', 'then',
  'else', 'dependencies', 'dependentSchemas', 'prefixItems', 'patternProperties', 'contains',
  'additionalItems', 'unevaluatedProperties', 'unevaluatedItems'];

function typeOf(node) {
  if (typeof node === 'boolean') return node ? 'any' : 'never';
  const inferred = node.properties ? 'object' : node.items !== undefined ? 'array' : null;
  if (node.type === undefined && !inferred) return Array.isArray(node.enum) ? 'enum' : 'any';
  const types = Array.isArray(node.type) ? node.type : [node.type === undefined ? inferred : node.type];
  if (!types.length || types.length > kinds.size || !types.every(type => kinds.has(type))) return null;
  return types.join(' | ') + (node.nullable === true && !types.includes('null') ? ' | null' : '');
}

function sensitive(text) {
  const credentials = /\b(?:Basic\s+[a-z0-9+/=]{8,}|sk-[\w-]{16,}|gh[pousr]_\w{20,}|github_pat_\w{20,}|eyJ[\w-]+\.[\w-]+\.[\w-]+)|:\/\/[^/\s]+@/i;
  return text.includes('__APIKIT_PRIVATE__') || credentials.test(text)
    || privateField(text.replace(/[=,：，?&]/g, ' '));
}

function description(text) {
  if (typeof text !== 'string' || text.length > 1024 || !text.trim()) return '';
  return sensitive(text) ? MASK : text.trim();
}

function property(path, key) {
  // Bracket notation keeps a literal "a.b" distinct from a child b of a.
  if (/[.[\]\s"\\]/.test(key)) return path + '[' + JSON.stringify(key) + ']';
  return path ? path + '.' + key : key;
}

const record = item => item !== null && typeof item === 'object' && !Array.isArray(item);
const badSchema = '结构定义无法预览，请检查 JSON Schema。';

// Follow only properties, items and references to this project's own models.
// Bound the expanded graph too. A tiny source can reuse a large model many times.
function outline(raw, models) {
  const rows = [], notes = new Set(), stack = new Set();
  let title = '', hiddenExample = false, remaining = 512;
  function warn(note) {
    notes.add(note);
    hiddenExample = true;
  }
  function visit(node, path, mandatory, depth, suppressed = false, masked = false, annotation = '', model = '') {
    if (--remaining < 0 || depth > 16 || path.length > 512) {
      return warn('字段较多或嵌套过深，仅展示部分结构。');
    }
    if (!record(node) && typeof node !== 'boolean') return warn(badSchema);
    const secret = !!node.writeOnly || (typeof node.format === 'string' && /^password$/i.test(node.format));
    if (secret) hiddenExample = true;
    const hide = suppressed || masked || secret;
    if (compound.some(key => Object.hasOwn(node, key)) || record(node.additionalProperties)) {
      warn('复杂约束未展开，请在源码中查看。');
    }
    if (Object.hasOwn(node, '$ref')) {
      const key = modelName(node.$ref);
      if (!key || !Object.hasOwn(models, key)) {
        return warn('引用未解析，请检查项目中的数据模型。');
      }
      if (stack.has(key)) return warn('检测到循环引用，已停止展开。');
      if (node.properties || node.items !== undefined) warn('引用旁的附加结构未展开。');
      stack.add(key);
      visit(models[key], path, mandatory, depth + 1, suppressed, hide, annotation || description(node.description), model || key);
      stack.delete(key);
      return;
    }
    const kind = typeOf(node);
    if (!kind) return warn(badSchema);
    const type = model && !hide && !privateField(model) && !model.includes('__APIKIT_PRIVATE__')
      ? model + ' · ' + kind : kind;
    const note = hide ? MASK : annotation || description(node.description);
    if (!path) {
      title = type;
      if (note && !node.properties && node.items === undefined) rows.push(['根节点', type, null, note]);
    } else if (!suppressed) rows.push([hide ? MASK : path, type, mandatory, note]);

    // Walk hidden descendants only for the example policy. In particular,
    // writeOnly fields within an array may have entirely ordinary names.
    if (node.properties !== undefined) {
      if (!record(node.properties)) return warn(badSchema);
      const required = node.required ?? [];
      if (!Array.isArray(required) || required.length > 512 || required.some(key => typeof key !== 'string')) return warn(badSchema);
      const names = new Set(required);
      for (const key in node.properties) {
        if (!Object.hasOwn(node.properties, key)) continue;
        if (remaining < 0) break;
        if (!within(key, 256) || !key.trim() || /\p{Cc}/u.test(key)) return warn(badSchema);
        const privateName = privateField(key) || key.includes('__APIKIT_PRIVATE__');
        visit(node.properties[key], property(path, key), names.has(key), depth + 1, hide, privateName);
      }
    }
    if (node.items !== undefined) visit(node.items, path + '[]', null, depth + 1, hide);
  }

  if (typeof raw !== 'string') warn(badSchema);
  else if (!within(raw, 256 * 1024)) warn('结构超过 256 KiB，已省略字段预览。');
  else {
    try { visit(parseSchema(raw), '', null, 0); }
    catch { warn(badSchema); }
  }
  return { rows, title, notes, hiddenExample };
}

const blank = source => source == null || (typeof source === 'string' && !source.trim());

// The request body lives on a different tab. Refuse to send it if its
// privacy annotations cannot be inspected or if any token looks private.
export function bodyValidationProblem(req, project) {
  const raw = req.body;
  if (req.body_kind !== 'json' || !raw?.trim()) return '请先在「调试 → Body」填写 JSON 请求正文。';
  if (!within(raw, 8 * 1024 * 1024)) return '请求正文超过 8 MiB，无法校验。';
  const blocked = '正文可能含私密内容，请先在「调试 → Body」移除敏感字段或改用桌面端校验。';
  if (req.secret) return blocked;
  const view = outline(req.request_schema, project.models || {});
  if (view.hiddenExample) return '请求结构含敏感标注或无法完整解析，请改用桌面端校验。';
  try {
    JSON.parse(raw);
    // Check every decoded string in the original JSON, including values
    // overwritten by duplicate keys. Never expand request variables.
    for (const [literal] of raw.matchAll(/"(?:[^"\\]|\\.)*"/g)) {
      const value = JSON.parse(literal);
      if (sensitive(value) || /^(?:key|passcode|pin)$/i.test(value) || value.includes('{{')) return blocked;
    }
  } catch { return '请先填写有效的 JSON 请求正文，校验时不替换变量。'; }
  return '';
}

function md(value) {
  return value.replace(/[\r\n\t]/g, ' ').replaceAll('&', '&amp;').replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;').replace(/[\\|*_[\]~\x60]/g, '\\$&');
}

export function contractDocument(req, project = {}) {
  const html = [], markdown = [];
  let hideExample = false;
  for (const [field, label] of [['request_schema', '请求结构'], ['schema', '响应结构']]) {
    const empty = blank(req[field]), checked = field === 'schema' && req.validate_response;
    if (empty && !checked) continue;
    const view = !empty ? outline(req[field], project.models || {}) : {
      title: '', rows: [], notes: ['已开启校验，请先设置响应结构。'], hiddenExample: true,
    };
    if (field === 'schema') hideExample = view.hiddenExample;
    const info = [view.title, checked && '发送后校验'].filter(Boolean).join(' · ');
    html.push('<section class="rq-contract"><h3>' + label + (info ? ' <small>' + esc(info) + '</small>' : '') + '</h3>');
    markdown.push('## ' + label + (info ? ' · ' + md(info) : ''), '');
    if (view.rows.length) {
      html.push('<table><thead><tr><th>字段路径</th><th>类型</th><th>必填</th><th>说明</th></tr></thead><tbody>');
      markdown.push('| 字段路径 | 类型 | 必填 | 说明 |', '| --- | --- | --- | --- |');
      for (const [name, type, required, note] of view.rows) {
        const flag = required === null ? '—' : required ? '是' : '否';
        html.push('<tr><th scope="row"><code>' + esc(name) + '</code></th><td><code>' + esc(type) + '</code></td><td>'
          + (required ? '<strong>是</strong>' : flag) + '</td><td>' + esc(note || '—') + '</td></tr>');
        markdown.push('| ' + [name, type, flag, note || '—'].map(md).join(' | ') + ' |');
      }
      html.push('</tbody></table>');
      markdown.push('');
    }
    for (const note of view.notes) {
      html.push('<p class="rq-note">' + esc(note) + '</p>');
      markdown.push(note, '');
    }
    html.push('</section>');
  }
  return { html: html.join(''), markdown: markdown.join('\n'), hideExample };
}
