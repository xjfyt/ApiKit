const entities = { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }
export function esc(value) {
  return String(value ?? '').replace(/[&<>"']/g, char => entities[char])
}

export function uid() {
  if (crypto.randomUUID) return crypto.randomUUID()
  const bytes = crypto.getRandomValues(new Uint8Array(16))
  bytes[6] = (bytes[6] & 15) | 64
  bytes[8] = (bytes[8] & 63) | 128
  const hex = Array.from(bytes, n => n.toString(16).padStart(2, '0')).join('')
  return [hex.slice(0, 8), hex.slice(8, 12), hex.slice(12, 16), hex.slice(16, 20), hex.slice(20)].join('-')
}

export async function copy(text) {
  if (navigator.clipboard?.writeText) return navigator.clipboard.writeText(String(text))
  const active = document.activeElement
  const box = document.createElement('textarea')
  box.value = String(text)
  box.style.cssText = 'position:fixed;top:-200vh'
  ;(document.querySelector('dialog[open]') ?? document.body).append(box)
  try {
    box.select()
    if (!document.execCommand('copy')) throw new Error('无法访问剪贴板，请手动复制')
  } finally {
    box.remove()
    active?.focus()
  }
}

const paths = {
  plus: 'M12 4v16M4 12h16',
  minus: 'M4 12h16',
  close: 'M5 5l14 14M5 19L19 5',
  check: 'M4 12l5 5L20 6',
  more: 'M4 12h.8m6.8 0h.8m6.8 0h.8',
  'chevron-down': 'M5 9l7 7 7-7',
  'chevron-right': 'M9 5l7 7-7 7',
  'chevron-left': 'M15 5l-7 7 7 7',
  play: 'M6 4l14 8-14 8z',
  stop: 'M6 5h12q1 0 1 1v12q0 1-1 1H6q-1 0-1-1V6q0-1 1-1Z',
  send: 'M2 10L22 2l-8 20-3-9ZM11 13L22 2',
  save: 'M5 3h11l5 5v11q0 2-2 2H5q-2 0-2-2V5q0-2 2-2ZM7 21v-8h10v8M8 3v5h7V3',
  copy: 'M11 9h8q2 0 2 2v8q0 2-2 2h-8q-2 0-2-2v-8q0-2 2-2ZM15 6V5q0-2-2-2H5Q3 3 3 5v8q0 2 2 2h1',
  trash: 'M3 6h18M9 6V3h6v3M5 6l1 13q0 2 2 2h8q2 0 2-2l1-13M10 10v7m4-7v7',
  edit: 'M4 16L17 3q1-1 2 0l2 2q1 1 0 2L8 20l-5 1zM14 6l4 4',
  refresh: 'M20 9A8.5 8.5 0 1 0 20 15M20 4v5h-5',
  search: 'M18 10.5a7.5 7.5 0 1 1-15 0 7.5 7.5 0 0 1 15 0ZM16 16l5 5',
  filter: 'M3 4h18v2l-7 8v5l-4 2v-7L3 6Z',
  menu: 'M3 6h18M3 12h18M3 18h18',
  api: 'M3 7h17l-4-4M21 17H4l4 4',
  graphql: 'M12 2L21 7V17L12 22L3 17V7ZM12 2l9 15H3Zm0 20L3 7h18Z',
  bolt: 'M13 2L3 14h8l-1 8L21 9h-9Z',
  file: 'M6 2h8l5 5v13q0 2-2 2H6q-2 0-2-2V4q0-2 2-2ZM13 2v6h6M8 12h7M8 16h5',
  folder: 'M4 5h5l3 3h8q2 0 2 2v8q0 2-2 2H4q-2 0-2-2V7q0-2 2-2Z',
  layers: 'M2 7l10-5 10 5-10 5ZM2 12l10 5 10-5M2 17l10 5 10-5',
  box: 'M3 7l9-5 9 5v10l-9 5-9-5ZM3 7l9 5 9-5M12 12v10',
  book: 'M12 6Q8 3 2 4v15q6-1 10 2 4-3 10-2V4q-6-1-10 2v15',
  database: 'M3 6a9 3.5 0 1 0 18 0A9 3.5 0 1 0 3 6v12a9 3.5 0 1 0 18 0V6M3 12a9 3.5 0 1 0 18 0',
  code: 'M6 6l-5 6 5 6M18 6l5 6-5 6M14 3l-4 18',
  globe: 'M2 12a10 10 0 1 1 20 0 10 10 0 1 1-20 0ZM8 12a4 10 0 1 0 8 0 4 10 0 1 0-8 0ZM2 12h20',
  clock: 'M2 12a10 10 0 1 1 20 0 10 10 0 1 1-20 0ZM12 6v6l4 2',
  'arrow-up': 'M12 20V4M5 11l7-7 7 7',
  'arrow-down': 'M12 4v16M5 13l7 7 7-7',
  'arrow-right': 'M4 12h16m-7-7 7 7-7 7',
  arrows: 'M3 7h17l-4-4M21 17H4l4 4',
  link: 'M10 13a5 5 0 0 0 7 0l4-4a4.5 4.5 0 0 0-6-6l-3 3M14 11a5 5 0 0 0-7 0l-4 4a4.5 4.5 0 0 0 6 6l3-3',
  upload: 'M12 15V3M6 9l6-6 6 6M3 15v4q0 2 2 2h14q2 0 2-2v-4',
  download: 'M12 3v12M6 9l6 6 6-6M3 15v4q0 2 2 2h14q2 0 2-2v-4',
  list: 'M8 6h13M8 12h13M8 18h13M3 6h.5M3 12h.5M3 18h.5',
  settings: 'M10 2h4l1 2.5 2 .9 2.5-.7 2 3.6L20 11v2l1.5 2.5-2 3.6-2.5-.6-2 1-1 2.5h-4l-1-2.5-2-1-2.5.6-2-3.6L4 13v-2L2.5 8.3l2-3.6 2.5.7 2-.9ZM8.5 12a3.5 3.5 0 1 0 7 0 3.5 3.5 0 1 0-7 0',
  shield: 'M12 2q4 3 9 3v5q0 8-9 12-9-4-9-12V5q5 0 9-3ZM8 12l3 3 5-6',
  users: 'M2 20v-2q0-4 7-4t7 4v2M5 7a4 4 0 1 1 8 0 4 4 0 1 1-8 0M17 4q6 3 0 6M18 14q4 1 4 5v1',
  user: 'M4 21v-2q0-5 8-5t8 5v2M8 7a4 4 0 1 1 8 0 4 4 0 1 1-8 0',
  lock: 'M6 10h12q2 0 2 2v7q0 2-2 2H6q-2 0-2-2v-7q0-2 2-2ZM7 10V8a5 5 0 0 1 10 0v2M12 14v3',
  logout: 'M10 3H5q-2 0-2 2v14q0 2 2 2h5M10 12h12m-5-5 5 5-5 5',
  home: 'M2 11L12 2l10 9M5 9v12h5v-7h4v7h5V9',
  history: 'M3 10a9 9 0 1 1 1 7M3 5v5h5M12 7v5l3 2',
  sun: 'M7 12a5 5 0 1 1 10 0 5 5 0 1 1-10 0M12 1v2M12 21v2M1 12h2M21 12h2M4 4l1.5 1.5M18.5 18.5 20 20M4 20l1.5-1.5M18.5 5.5 20 4',
  moon: 'M20 15A9 9 0 0 1 9 3a9.5 9.5 0 1 0 11 12Z',
  monitor: 'M4 3h16q2 0 2 2v10q0 2-2 2H4q-2 0-2-2V5q0-2 2-2ZM12 17v4m-5 0h10',
  cloud: 'M6 19h12a5 5 0 0 0 0-10 7 7 0 0 0-13 1 4.6 4.6 0 0 0 1 9Z',
  terminal: 'M4 5l7 7-7 7m9 0h7',
  test: 'M8 2h8M9 2v7l-6 10q-1 3 3 3h12q4 0 3-3L15 9V2M6 14h12',
  alert: 'M10 4q2-3 4 0l8 15q1 2-1 2H3q-2 0-1-2ZM12 9v5m0 3v.2',
  info: 'M2 12a10 10 0 1 1 20 0 10 10 0 1 1-20 0ZM12 11v6m0-10v.3',
  eye: 'M1 12q11-16 22 0-11 16-22 0ZM9 12a3 3 0 1 1 6 0 3 3 0 1 1-6 0',
  'eye-off': 'M2 2l20 20M4 9l-3 3q6 9 14 7M8 5q9-3 15 7l-3 4',
  branch: 'M4 5a2 2 0 1 1 4 0 2 2 0 1 1-4 0M4 19a2 2 0 1 1 4 0 2 2 0 1 1-4 0M16 7a2 2 0 1 1 4 0 2 2 0 1 1-4 0M6 7v10m0 0q2-5 7-5t5-3',
  braces: 'M9 3Q6 3 6 6v3q0 3-4 3 4 0 4 3v3q0 3 3 3M15 3q3 0 3 3v3q0 3 4 3-4 0-4 3v3q0 3-3 3',
  sliders: 'M3 7h5m5 0h8M3 17h10m5 0h3M8 7a2.5 2.5 0 1 0 5 0 2.5 2.5 0 1 0-5 0M13 17a2.5 2.5 0 1 0 5 0 2.5 2.5 0 1 0-5 0',
  expand: 'M3 9V3h6M15 3h6v6M21 15v6h-6M9 21H3v-6',
  collapse: 'M9 3v6H3M15 3v6h6M15 21v-6h6M9 21v-6H3',
  calendar: 'M3 5h18v16H3ZM3 10h18M8 2v5m8-5v5',
  clipboard: 'M8 4H4v17h16V4h-4M8 2h8v5H8ZM8 12h8M8 16h5',
}

export function icon(name, size = 16) {
  return `<svg width="${Number(size)}" height="${Number(size)}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="${name === 'more' ? 3 : 1.75}" stroke-linecap="round" stroke-linejoin="round" class="glyph" aria-hidden="true"><path d="${Object.hasOwn(paths, name) ? paths[name] : paths.info}"/></svg>`
}

// Deliberately small Markdown subset. Never interpret raw HTML, links, images or embeds.
function inline(text) {
  return esc(text).replace(/(`[^`\n]+`|\*\*[^*\n]+\*\*)/g, part =>
    part.startsWith('`') ? '<code>' + part.slice(1, -1) + '</code>' : '<strong>' + part.slice(2, -2) + '</strong>')
}

export function markdown(value) {
  const text = String(value ?? '')
  if (text.length > 262144) return `<pre class="md-raw">${esc(text)}</pre>`
  const html = []
  let fenced = false, list = '', paragraph = []
  function flush() {
    if (paragraph.length) html.push('<p>' + paragraph.join('<br>') + '</p>')
    paragraph = []
    if (list) html.push('</' + list + '>')
    list = ''
  }
  for (const line of text.split(/\r?\n/)) {
    if (/^\s*```/.test(line)) {
      flush()
      html.push(fenced ? '</code></pre>' : '<pre><code>')
      fenced = !fenced
      continue
    }
    if (fenced) {
      html.push(esc(line) + '\n')
      continue
    }
    const heading = line.match(/^(#{1,6})\s+(.+)$/)
    const item = line.match(/^\s*([-*+]|\d+\.)\s+(.+)$/)
    if (item) {
      const type = item[1].endsWith('.') ? 'ol' : 'ul'
      if (type !== list) {
        flush()
        html.push('<' + type + '>')
        list = type
      }
      html.push('<li>' + inline(item[2]) + '</li>')
    } else if (heading) {
      flush()
      const tag = 'h' + heading[1].length
      html.push('<' + tag + '>' + inline(heading[2]) + '</' + tag + '>')
    } else if (line.startsWith('> ')) {
      flush()
      html.push('<blockquote>' + inline(line.slice(2)) + '</blockquote>')
    } else if (!line.trim()) flush()
    else {
      if (list) flush()
      paragraph.push(inline(line))
    }
  }
  flush()
  if (fenced) html.push('</code></pre>')
  return '<article class="md-output">' + html.join('') + '</article>'
}
