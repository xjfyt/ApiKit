import { esc, icon } from './ui.js'

const types = ['object', 'array', 'string', 'integer', 'number', 'boolean', 'null']
const isMap = value => !!value && typeof value === 'object' && !Array.isArray(value)
const bytes = value => new TextEncoder().encode(value).length
const maxBytes = 256 * 1024
const maxFields = 512
const maxDepth = 16

function checkKey(key) {
  if (typeof key !== 'string' || !key.trim() || /\p{Cc}/u.test(key) || bytes(key) > 256) {
    throw new Error('字段名不可为空，不能包含控制字符，且不能超过 256 字节')
  }
}

// Compare the decimal significand and exponent before and after conversion.
// A large integer or rounded decimal constraint must survive a round trip.
function decimal(token) {
  const [mantissa, exp = 0] = token.toLowerCase().split('e')
  const fraction = mantissa.split('.')[1] || ''
  const digits = mantissa.replace('.', '').replace(/^(-?)0+/, '$1')
  let end = digits.length
  while (digits[end - 1] === '0') end--
  const significant = digits.slice(0, end)
  if (!significant || significant === '-') return '0'
  return significant + 'e' + (+exp - fraction.length + digits.length - significant.length)
}

function parseSource(raw, sample) {
  if (bytes(raw) > maxBytes) throw new Error('内容超过 256 KiB，请缩小后再编辑')
  let value
  try { value = JSON.parse(raw) } catch {
    throw new Error(sample ? '请填写有效的 JSON 示例' : '原文不是有效的 JSON，请先在源码中修正')
  }
  // JSON.parse silently keeps only the last duplicate. Check keys after
  // decoding escapes, including keys inside arrays and advanced constraints.
  const stack = []
  const tokens = /("(?:[^"\\]|\\.)*")\s*(:?)|[{}\[\]]|true|false|null|(-?\d+(?:\.\d+)?(?:[eE][+-]?\d+)?)/g
  const shape = raw.replace(tokens, (token, quoted, colon, numeric) => {
    if (token === '{' || token === '[') {
      if (stack.length >= (sample ? maxDepth + 1 : 64)) throw new Error('JSON 嵌套层级过深')
      stack.push(new Set())
    } else if (token === '}' || token === ']') stack.pop()
    else if (colon) {
      const key = JSON.parse(quoted)
      if (sample) checkKey(key)
      if (stack.at(-1).has(key)) throw new Error('JSON 中包含重复字段名，请在原文中修正')
      stack.at(-1).add(key)
    } else if (sample) {
      if (stack.length > maxDepth) throw new Error('示例嵌套不能超过 16 层')
      // Replace values with type markers. Keep decimal syntax such as 1.0
      // distinct from integers even though JSON.parse gives both the value 1.
      if (quoted) return '""'
      if (numeric) {
        if (!Number.isFinite(+numeric)) throw new Error('示例中的数字超出可处理范围')
        return /[.eE]/.test(numeric) ? '0.5' : '0'
      }
      if (token === 'true') return 'false'
    } else if (numeric) {
      const n = Number(numeric)
      if (!Number.isFinite(n) || (Number.isInteger(n) && !Number.isSafeInteger(n))
          || decimal(numeric) !== decimal(String(n))) {
        throw new Error('数值精度超出可视化编辑范围，请使用源码编辑')
      }
    }
    return token
  })
  return sample ? JSON.parse(shape) : value
}

function validate(root) {
  let count = 0
  function visit(node, depth) {
    if (++count > maxFields || depth > maxDepth) throw new Error('可视化编辑最多支持 512 个节点和 16 层嵌套')
    if (typeof node === 'boolean') return
    if (!isMap(node)) throw new Error('JSON Schema 节点应为对象或布尔值')
    if ('description' in node && typeof node.description !== 'string') throw new Error('description 应为文字')
    if ('type' in node) {
      const kinds = Array.isArray(node.type) ? node.type : [node.type]
      if (!kinds.length || new Set(kinds).size !== kinds.length || kinds.some(t => !types.includes(t))) {
        throw new Error('type 包含重复或不支持的类型，请使用源码编辑')
      }
    }
    if ('required' in node && (!Array.isArray(node.required) || node.required.some(k => typeof k !== 'string')
        || new Set(node.required).size !== node.required.length)) throw new Error('required 应为不重复的字段名数组')
    if ('properties' in node) {
      if (!isMap(node.properties)) throw new Error('properties 应为字段对象')
      for (const [key, child] of Object.entries(node.properties)) {
        checkKey(key)
        visit(child, depth + 1)
      }
    }
    if ('items' in node && !Array.isArray(node.items)) visit(node.items, depth + 1)
  }
  visit(root, 0)
  return root
}

export function parseSchema(source) {
  if (!source.trim()) return { type: 'object', properties: {} }
  return validate(parseSource(source, false))
}

// A sample supplies field names and types only. An absent field, mixed types
// or an empty array cannot establish a requirement or a default value.
export function inferSchema(text) {
  const sample = parseSource(text, true)
  let remaining = maxFields
  function infer(values, depth) {
    if (--remaining < 0) throw new Error('生成的结构超过 512 个节点')
    if (depth > maxDepth) throw new Error('示例嵌套不能超过 16 层')
    const kinds = new Set(values.map(value => value === null ? 'null'
      : Array.isArray(value) ? 'array' : Number.isInteger(value) ? 'integer' : typeof value))
    if (kinds.has('number')) kinds.delete('integer')
    if (kinds.size !== 1) return {}
    const [type] = kinds
    if (type === 'array') return { type, items: infer(values.flat(), depth + 1) }
    if (type !== 'object') return { type }
    const fields = new Map()
    for (const row of values) for (const [key, value] of Object.entries(row)) {
      if (!fields.has(key)) {
        if (fields.size >= remaining) throw new Error('生成的结构超过 512 个节点')
        fields.set(key, [])
      }
      fields.get(key).push(value)
    }
    return { type, properties: Object.fromEntries([...fields].map(([key, items]) => [key, infer(items, depth + 1)])) }
  }
  return validate(infer([sample], 0))
}

const complex = ['$ref', '$dynamicRef', '$recursiveRef', 'allOf', 'anyOf', 'oneOf', 'not', 'if', 'then', 'else',
  'dependencies', 'dependentRequired', 'dependentSchemas', 'prefixItems']
function locked(node) {
  return !isMap(node) || complex.some(k => Object.hasOwn(node, k)) || Array.isArray(node.type) || Array.isArray(node.items)
}
function kind(node) {
  if (typeof node === 'boolean') return String(node)
  if (Object.hasOwn(node, '$ref')) return '$ref'
  if (Array.isArray(node.type)) return node.type.join(' | ')
  return node.type || ('properties' in node ? 'object' : 'items' in node ? 'array' : '')
}
function allowType(node, root, path) {
  if (locked(node)) return false
  if (Object.keys(node.properties || {}).length || node.required?.length) return false
  if ('items' in node && (!isMap(node.items) || Object.keys(node.items).length)) return false
  if (('items' in node || 'properties' in node || 'required' in node) && referenced(root, path)) return false
  return Object.keys(node).every(k => ['type', 'description', 'title', 'properties', 'required', 'items', '$schema'].includes(k))
}
function getNode(root, path) {
  let current = root
  for (const part of path) {
    if (locked(current)) throw new Error('该节点含引用或复合约束，请在源码中编辑')
    if (part === null && kind(current) === 'array' && 'items' in current) current = current.items
    else if (typeof part === 'string' && kind(current) === 'object' && Object.hasOwn(current.properties || {}, part)) {
      current = current.properties[part]
    } else throw new Error('字段已变更，请重新选择')
  }
  return current
}

// Do not invalidate a reference to a field or any of its descendants.
// References are never fetched, followed or replaced by expanded objects.
function referenced(root, path) {
  const pointer = path.map(k => k === null ? '/items' : '/properties/' + k.replaceAll('~', '~0').replaceAll('/', '~1')).join('')
  function find(node) {
    if (!node || typeof node !== 'object') return false
    return Object.entries(node).some(([key, value]) => {
      if (!['$ref', '$dynamicRef', '$recursiveRef'].includes(key) || typeof value !== 'string') return find(value)
      try { return (decodeURIComponent(value) + '/').includes(pointer + '/') } catch { return true }
    })
  }
  return find(root)
}

export function editSchema(root, path, patch) {
  const draft = structuredClone(root)
  const node = getNode(draft, path)
  const parent = path.length ? getNode(draft, path.slice(0, -1)) : null
  const old = path.at(-1)
  const field = typeof old === 'string'
  const name = Object.hasOwn(patch, 'name') ? patch.name : old
  if (patch.remove || name !== old || 'required' in patch) {
    if (!field) throw new Error('根节点与数组元素没有独立字段名')
    let required = parent.required || []
    if (name !== old || patch.remove) {
      if (referenced(root, path)) throw new Error('该字段仍被引用，请先在源码中处理引用')
      checkKey(name)
      if (name !== old && (Object.hasOwn(parent.properties, name) || required.includes(name))) {
        throw new Error('同级已存在此字段名')
      }
      parent.properties = Object.fromEntries(Object.entries(parent.properties)
        .filter(([key]) => !patch.remove || key !== old).map(([key, value]) => [key === old ? name : key, value]))
      required = required.filter(key => !patch.remove || key !== old).map(key => key === old ? name : key)
    }
    if (!patch.remove && 'required' in patch) {
      if (patch.required && !required.includes(name)) required.push(name)
      if (!patch.required) required = required.filter(key => key !== name)
    }
    if (required.length) parent.required = required
    else if (parent.required?.length) delete parent.required
    if (patch.remove) return validate(draft)
  }
  if (locked(node)) throw new Error('引用、布尔结构和复合约束请使用源码编辑')
  if ('type' in patch && patch.type !== kind(node)) {
    if ((patch.type !== '' && !types.includes(patch.type)) || !allowType(node, root, path)) {
      throw new Error('请先移除子字段或在源码中调整类型约束')
    }
    for (const key of ['properties', 'required', 'items']) delete node[key]
    if (patch.type) node.type = patch.type
    else delete node.type
    if (node.type === 'object') node.properties = {}
    if (node.type === 'array') node.items = {}
  }
  if ('description' in patch && patch.description !== node.description) {
    if (patch.description) node.description = patch.description
    else delete node.description
  }
  if ('add' in patch) {
    if (kind(node) !== 'object') throw new Error('只能在对象中添加字段')
    checkKey(patch.add)
    if (Object.hasOwn(node.properties || {}, patch.add) || node.required?.includes(patch.add)) {
      throw new Error('同级已存在此字段名')
    }
    node.properties = { ...node.properties, [patch.add]: { type: 'string' } }
  }
  if (patch.defineItems) {
    if (kind(node) !== 'array' || 'items' in node) throw new Error('无法替换现有的数组元素')
    node.items = {}
  }
  return validate(draft)
}

const encode = path => JSON.stringify(path)
const buttons = (cmd, label, glyph, css = '') => `<button type="button" data-sch="${cmd}" class="btn ${css}">${glyph ? icon(glyph, 15) : ''}${label}</button>`
const tool = (cmd, label, glyph) => `<button type="button" class="icon-btn" data-sch="${cmd}" aria-label="${esc(label)}" title="${esc(label)}">${icon(glyph, 15)}</button>`

// Use integer row indexes in markup. A property named "a.b", "items", or
// "__proto__" must never be interpreted as part of a selector or object path.
function tree(draft, selection, folded) {
  const paths = []
  function row(node, path, required) {
    const name = path.length ? path.at(-1) ?? '数组元素' : '根节点'
    const typed = kind(node)
    const i = paths.push(path) - 1
    const selected = encode(path) === encode(selection)
    const object = !locked(node) && typed === 'object'
    const array = !locked(node) && typed === 'array'
    const children = object ? Object.entries(node.properties || {})
      : array && 'items' in node ? [[null, node.items]] : []
    const collapsed = folded.has(encode(path))
    const glyph = locked(node) ? 'lock' : object ? 'braces' : array ? 'list' : 'file'
    return `<div class="sch-line${selected ? ' sch-active' : ''}" data-row="${i}" style="--depth:${Math.min(6, path.length)}">
      ${children.length ? tool('fold', collapsed ? '展开' : '折叠', collapsed ? 'chevron-right' : 'chevron-down') : '<i></i>'}
      <button type="button" data-sch="select" aria-pressed="${selected}" title="${esc(name)}">
        ${icon(glyph, 15)}<span class="truncate">${esc(name)}</span>
        ${required ? '<b aria-label="必填">*</b>' : ''}<code class="truncate">${esc(typed || '任意')}</code>
      </button>
      ${object ? tool('add', '在' + name + '中添加字段', 'plus') : ''}
    </div>${collapsed ? '' : children.map(([key, child]) =>
      row(child, [...path, key], key !== null && node.required?.includes(key))).join('')}`
  }
  return { html: row(draft, [], false), paths }
}

function inspector(root, path) {
  const node = getNode(root, path)
  const name = path.at(-1)
  const field = typeof name === 'string'
  const required = field && getNode(root, path.slice(0, -1)).required?.includes(name)
  const type = kind(node)
  const heading = field ? '字段属性' : path.length ? '数组元素' : '根节点'
  const label = path.map(k => k === null ? '[]' : ' / ' + k).join('')
  const head = `<div class="sch-title row"><strong>${heading}</strong><span class="spacer"></span>
    ${field ? tool('remove', '删除字段', 'trash') : ''}</div>
    <p class="sch-path mono" title="$${esc(label)}">$${esc(label)}</p>`
  if (locked(node)) return head + `<div class="sch-note">${icon('lock')} 这个节点使用了引用、布尔结构或复合约束，请在源码中编辑。</div>
      <pre class="sch-reference">${esc(JSON.stringify(node, null, 2))}</pre>`
  const standard = ['type', 'items', 'properties', 'required', 'description']
  const extras = Object.keys(node).filter(k => !standard.includes(k))
  const editableType = allowType(node, root, path)
  return head + `${field ? `<label>字段名<input data-edit="name" autocomplete="off" spellcheck="false" value="${esc(name)}" /></label>` : ''}
    <div class="row sch-type">
      <label>类型<select data-edit="type"${editableType ? '' : ' disabled'}>
        <option value="">任意</option>
        ${types.map(value => `<option ${type === value ? 'selected' : ''}>${value}</option>`).join('')}
      </select></label>
      ${field ? `<label class="sch-check"><input type="checkbox" data-edit="required" ${required ? 'checked' : ''}>必填</label>` : ''}
    </div>
    ${!editableType ? '<small class="muted">切换类型前，请先处理子字段、引用或其他约束。</small>' : ''}
    <label>说明<textarea rows="3" placeholder="补充字段含义或使用约束" data-edit="description">${esc(node.description || '')}</textarea></label>
    ${type === 'object' ? buttons('add', '添加子字段', 'plus', 'small')
      : type === 'array' ? buttons('items', 'items' in node ? '编辑数组元素' : '设置数组元素', 'list', 'small') : ''}
    ${extras.length ? `<p class="sch-note">${icon('lock', 14)} 保留原有约束 · ${esc(extras.join('、'))}</p>` : ''}`
}

export function openSchema({ source = '', example = '', exampleLabel = '响应示例', title = 'JSON Schema', readonly, apply }) {
  if (readonly || typeof apply !== 'function') return
  const dialog = document.createElement('dialog')
  dialog.className = 'sch-dialog'
  dialog.setAttribute('aria-label', title + ' · 可视化编辑')
  dialog.innerHTML = `<header class="row"><span class="sch-mark">${icon('braces', 20)}</span>
      <h2>${esc(title)}</h2><small class="muted">JSON Schema</small><span class="spacer"></span>
      ${tool('close', '关闭', 'close')}</header>
    <main></main>
    <footer class="row"><p role="alert"></p><span class="spacer"></span><div class="row"></div></footer>`
  const main = dialog.querySelector('main')
  const actions = dialog.querySelector('footer div')
  const alert = dialog.querySelector('[role=alert]')
  const warning = message => { alert.textContent = message }
  const history = []
  const folded = new Set()
  let draft, path = [], paths, mode, preview
  const start = () => {
    draft = parseSchema(source)
    edit()
  }

  function edit() {
    mode = 'edit'
    warning('')
    const { html, paths: visible } = tree(draft, path, folded)
    paths = visible
    const top = main.querySelector('.sch-tree')?.scrollTop || 0
    main.innerHTML = `<div class="sch-columns">
      <section class="sch-outline">
        <div class="row sch-bar"><strong>字段结构</strong><span class="spacer"></span>
          ${buttons('undo', '撤销', null, 'small ghost')}
          ${buttons('sample', '从示例生成', 'braces', 'small')}</div>
        <div class="sch-tree">${html}</div>
      </section>
      <section class="sch-inspector">${inspector(draft, path)}</section>
    </div>`
    main.querySelector('[data-sch=undo]').disabled = !history.length
    const treePane = main.querySelector('.sch-tree')
    treePane.scrollTop = top
    const active = treePane.querySelector('.sch-active')
    active?.scrollIntoView({ block: 'nearest', inline: 'nearest' })
    actions.innerHTML = buttons('close', '取消') + buttons('review', '预览结构', 'eye', 'primary')
  }

  function save(next) {
    if (next === draft) return
    history.push({ draft, path })
    if (history.length > 12) history.shift()
    draft = next
  }

  // Commit the inspector atomically before navigating. A rejected duplicate
  // keeps the user's unfinished input intact and never reaches the caller.
  function flush(target) {
    const changes = {}
    for (const input of main.querySelectorAll('[data-edit]')) {
      if (input.disabled || !input.hasAttribute('data-touched')) continue
      changes[input.dataset.edit] = input.type === 'checkbox' ? input.checked : input.value
    }
    if (!Object.keys(changes).length) return target
    save(editSchema(draft, path, changes))
    if ('name' in changes) {
      const oldPath = path
      path = [...path.slice(0, -1), changes.name]
      if (target && oldPath.every((key, i) => target[i] === key)) target = [...path, ...target.slice(path.length)]
      folded.clear()
    }
    main.querySelectorAll('[data-touched]').forEach(el => el.removeAttribute('data-touched'))
    return target
  }

  function previewSchema(value, importing) {
    let text = JSON.stringify(value, null, 2)
    if (bytes(text) > maxBytes) text = JSON.stringify(value)
    if (bytes(text) > maxBytes) throw new Error('结构超过 256 KiB，请精简后再试')
    preview = text
    mode = importing ? 'import' : 'review'
    main.innerHTML = `<div class="sch-preview">
      <h3>${importing ? '示例生成的结构' : '结构预览'}</h3>
      <p class="muted">${importing ? '使用后将替换当前编辑中的结构，可以撤销。' : '应用后只会更新当前草稿，保存后项目成员才能看到更改。'}</p>
      <pre tabindex="0"></pre></div>`
    main.querySelector('pre').textContent = text
    actions.innerHTML = buttons('edit', '返回编辑') + (importing
      ? buttons('replace', '使用此结构', 'check', 'primary')
      : buttons('apply', '应用到草稿', 'check', 'primary'))
  }

  function samples() {
    mode = 'sample'
    main.innerHTML = `<div class="sch-preview">
      <h3>从 JSON 示例生成</h3>
      <p class="muted">${example.trim() ? `留空时使用当前${esc(exampleLabel)}，也可以在这里粘贴其他 JSON。` : '粘贴一份 JSON 示例，先预览再替换当前结构。'}仅提取字段名与类型，必填项请手动确认。</p>
      <textarea class="mono" aria-label="JSON 示例" autocomplete="off" spellcheck="false"
        placeholder="${example.trim() ? '已提供' + esc(exampleLabel) : '{&quot;items&quot;: [{&quot;id&quot;: 1}]}'}"></textarea>
      </div>`
    actions.innerHTML = buttons('edit', '返回编辑') + buttons('infer', '生成预览', 'eye', 'primary')
    main.querySelector('textarea').focus()
  }

  dialog.oninput = event => {
    if (event.target.dataset.edit) {
      event.target.setAttribute('data-touched', '')
      main.querySelector('[data-sch=undo]').disabled = false
    }
    warning('')
  }
  dialog.onchange = event => {
    if (mode === 'edit' && event.target.dataset.edit === 'type') {
      event.target.setAttribute('data-touched', '')
      try {
        flush()
        edit()
        main.querySelector('[data-edit=type]')?.focus()
      } catch (e) { warning(e.message) }
    }
  }
  dialog.onkeydown = event => {
    event.stopPropagation()
    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 's') event.preventDefault()
    if (event.key === 'Enter' && !event.isComposing && event.target.dataset.edit === 'name') {
      event.preventDefault()
      try { flush(); edit(); main.querySelector('[data-edit=description]')?.focus() }
      catch (e) { warning(e.message) }
    }
  }
  dialog.onclick = event => {
    const button = event.target.closest('button[data-sch]')
    if (!button || button.disabled || !dialog.open || readonly) return
    const cmd = button.dataset.sch
    if (cmd === 'close') { dialog.close(); return }
    warning('')
    const before = draft
    try {
      if (mode === 'edit') {
        if (cmd === 'undo' && main.querySelector('[data-touched]')) return edit()
        const index = button.closest('[data-row]')?.dataset.row
        const target = flush(index == null ? path : paths[index])
        if (cmd === 'sample') return samples()
        if (cmd === 'review') return previewSchema(draft, false)
        if (cmd === 'undo' && history.length) {
          const previous = history.pop()
          draft = previous.draft
          path = previous.path
          folded.clear()
        }
        if (cmd === 'select') path = target
        if (cmd === 'fold') {
          const id = encode(target)
          if (folded.has(id)) folded.delete(id)
          else {
            folded.add(id)
            if (target.every((k, i) => path[i] === k)) path = target
          }
        }
        if (cmd === 'add') {
          const node = getNode(draft, target)
          let i = 1
          while (Object.hasOwn(node.properties || {}, 'field' + i) || node.required?.includes('field' + i)) i++
          const name = 'field' + i
          save(editSchema(draft, target, { add: name }))
          path = [...target, name]
          folded.delete(encode(target))
        }
        if (cmd === 'items') {
          if (!('items' in getNode(draft, path))) save(editSchema(draft, path, { defineItems: true }))
          folded.delete(encode(path))
          path = [...path, null]
        }
        if (cmd === 'remove') {
          if (!confirm('删除此字段和它的全部子字段？')) return edit()
          save(editSchema(draft, path, { remove: true }))
          path = path.slice(0, -1)
          folded.clear()
        }
        edit()
        if (cmd === 'add') {
          const name = main.querySelector('[data-edit=name]')
          name.focus()
          name.select()
        }
      } else if (cmd === 'edit') edit()
      else if (mode === 'sample' && cmd === 'infer') {
        const raw = main.querySelector('textarea').value
        previewSchema(inferSchema(raw.trim() ? raw : example), true)
      } else if (mode === 'import' && cmd === 'replace') {
        save(parseSchema(preview))
        folded.clear()
        path = []
        edit()
      } else if (mode === 'review' && cmd === 'apply') {
        apply(preview)
        dialog.close()
      }
    } catch (e) {
      if (mode === 'edit' && before !== draft) edit()
      warning(e.message)
    }
  }
  dialog.onclose = () => dialog.remove()
  document.body.append(dialog)
  try { start() } catch (e) {
    main.innerHTML = `<div class="sch-fallback">${icon('alert', 24)}<h3>无法打开可视化编辑器</h3><p>当前草稿已保留，请返回源码编辑。</p></div>`
    warning(e.message)
    actions.innerHTML = buttons('close', '返回源码')
  }
  dialog.showModal()
}
