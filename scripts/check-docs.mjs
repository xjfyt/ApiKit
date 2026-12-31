import { existsSync, readdirSync, readFileSync, realpathSync } from 'node:fs';
import { dirname, isAbsolute, join, relative, resolve, sep } from 'node:path';
import { fileURLToPath } from 'node:url';

// Check the repository itself, even when invoked from another working directory.
const entry = fileURLToPath(import.meta.url);
export const repo = dirname(dirname(entry));

export function localPath(root, path) {
  if (!path || /^[\\/]|^[a-z]+:/i.test(path)) return null;
  const lexical = resolve(root, path);
  const inside = file => {
    const rel = relative(root, file);
    return rel !== '..' && !rel.startsWith('..' + sep) && !isAbsolute(rel);
  };
  if (!inside(lexical) || !existsSync(lexical)) return null;
  return inside(realpathSync(lexical)) ? lexical : null;
}

const numbered = /^\d\d-[a-z0-9]+(?:-[a-z0-9]+)*$/;
const auxiliary = /^docs\/(?:07-inspired|09-archive|assets|08-progress\/releases)\//;
const cn = n => {
  const digits = '零一二三四五六七八九';
  if (n < 10) return digits[n];
  return (n < 20 ? '' : digits[Math.floor(n / 10)]) + '十' + (n % 10 ? digits[n % 10] : '');
};
const prefixes = [
  null, null, n => cn(n) + '、', n => n + '、', n => '（' + n + '）',
  n => String.fromCodePoint(0x245f + n) + '、',
];

// Keep line numbers stable when examples include headings or Markdown links.
function prose(content, warn) {
  let fence;
  const lines = content.split(/\r?\n/).map((line, i) => {
    if (fence) {
      if (fence.test(line.trim())) fence = null;
      return '';
    }
    const open = line.match(/^\s*(`{3,}|~{3,})(.*)$/);
    if (!open) return line;
    if (!open[2].trim()) warn(`第 ${i + 1} 行的代码块缺少语言`);
    fence = new RegExp(`^${open[1][0]}{${open[1].length},}$`);
    return '';
  });
  if (fence) warn('代码块未闭合');
  return lines.join('\n');
}

function inspectPage(text, path, warn) {
  let previous = 0;
  const counts = Array(6).fill(0);
  for (const m of text.matchAll(/^(#{1,6})[ \t]+(.+)$/gm)) {
    const level = m[1].length;
    if (!previous && level !== 1) warn('首个标题应为 H1');
    if (level > 5) { warn('最多使用五级标题'); continue; }
    if (level > previous + 1) warn(`标题从 H${previous} 跳到 H${level}`);
    previous = level;
    counts.fill(0, level + 1);
    const n = ++counts[level];
    if (level === 1) {
      if (/^(?:[一二三四五六七八九十]+|\d+)、/.test(m[2])) warn('H1 不带章节序号');
      continue;
    }
    const expected = prefixes[level](n);
    if (!m[2].startsWith(expected)) warn(`标题「${m[2]}」应以 ${expected} 开头`);
  }
  if (counts[1] !== 1) warn('文档应有且仅有一个 H1');
  const header = text.slice(text.search(/^#[ \t]/m)).split(/^##[ \t]/m, 1)[0];
  if (!/^>\s*\*\*维护提示\*\*.+\S/m.test(header)) warn('缺少维护提示');
  const date = header.match(/^>\s*\*\*最后验证\*\*.*?(\d{4}-\d{2}-\d{2})/m)?.[1];
  if (!date || !Number.isFinite(Date.parse(date)) || new Date(date).toISOString().slice(0, 10) !== date) {
    warn('最后验证应为有效日期 YYYY-MM-DD');
  }
  if (/^docs\/(?:01-overview|02-getting-started|03-config|04-modules|06-build)\//.test(path)
    && !/(?:overview|catalog)\.md$/.test(path) && !header.includes('**对应代码**')) warn('缺少对应代码');
  return header;
}

export function auditDocs(root, strict = false) {
  const errors = [], warnings = [], pages = [], links = new Map();
  const warn = message => (strict ? errors : warnings).push(message);
  const walk = dir => {
    for (const item of readdirSync(join(root, dir), { withFileTypes: true })) {
      const path = dir + '/' + item.name;
      if (item.isDirectory()) {
        if (!auxiliary.test(path + '/') && !numbered.test(item.name)) errors.push(`${path} 目录需两位序号及 kebab-case`);
        walk(path);
      } else if (/\.md$/i.test(item.name) && (!auxiliary.test(path) || path === 'docs/assets/README.md')) {
        if (!['docs/README.md', 'docs/assets/README.md', 'docs/00-doc-rules.md'].includes(path)
          && (dir === 'docs' || !numbered.test(item.name.slice(0, -3)))) errors.push(`${path} 文件需归入编号目录，使用两位序号及 kebab-case`);
        pages.push(path);
      }
    }
  };
  walk('docs');
  const sections = readdirSync(join(root, 'docs'), { withFileTypes: true })
    .filter(d => d.isDirectory() && numbered.test(d.name)).map(d => d.name).sort();
  sections.forEach((name, i) => {
    if (Number(name.slice(0, 2)) !== i + 1) errors.push(`docs/${name} 顶层目录应从 01 连续编号`);
  });
  for (const path of ['docs/README.md', 'docs/00-doc-rules.md']) {
    if (!pages.includes(path)) errors.push(`缺少 ${path}`);
  }
  for (const path of ['README.md', ...pages]) {
    const file = localPath(root, path);
    if (!file) { errors.push(`无效文档 ${path}`); continue; }
    const report = message => warn(`${path}  ${message}`);
    const text = prose(readFileSync(file, 'utf8'), report);
    const header = inspectPage(text, path, report);
    // The prose may describe a directory that must not be created. Only
    // enforce directory references in the explicit source list.
    const codePaths = new Set();
    for (const [, code] of header.matchAll(/^>\s*-\s*`([^`\n]+)`/gm)) codePaths.add(code);
    for (const [, code] of text.matchAll(/`((?:\.github|\.githooks|src|crates|docs|assets|scripts|skills)\/[A-Za-z0-9_./-]+\.(?:rs|toml|mjs|md|json|sh|ya?ml|png))`/g)) codePaths.add(code);
    for (const code of codePaths) if (!localPath(root, code)) report(`代码路径不存在 ${code}`);
    const targets = new Set();
    const body = text.replace(/`[^`\n]*`/g, '');
    for (const [, raw] of body.matchAll(/(?:\]\(\s*<?|(?:src|href)=["'])([^"' >)\n]+)/g)) {
      if (/^(?:https?:|mailto:|#)/i.test(raw)) continue;
      let ref;
      try { ref = decodeURIComponent(raw.split(/[?#]/)[0]); } catch { /* Report invalid URLs below. */ }
      const dest = ref && !/^([a-z]+:|[\\/])/i.test(ref) && localPath(root, join(dirname(path), ref));
      if (!dest) errors.push(`${path}  无效仓库链接 ${raw}`);
      else targets.add(relative(root, dest).split(sep).join('/'));
    }
    links.set(path, targets);
  }
  const seen = new Set(['docs/README.md']);
  for (const path of seen) {
    for (const next of links.get(path) || []) if (next.startsWith('docs/')) seen.add(next);
  }
  for (const path of pages) if (!seen.has(path)) warn(`文档中心无法到达 ${path}`);
  return { errors, warnings, pages: pages.length + 1 };
}

if (process.argv[1] && resolve(process.argv[1]) === entry) {
  const args = process.argv.slice(2);
  if (args.length && !(args.length === 1 && args[0] === '--strict')) {
    console.error('用法  node scripts/check-docs.mjs [--strict]');
    process.exitCode = 1;
  } else {
    const { errors, warnings, pages } = auditDocs(repo, args.length === 1);
    for (const issue of [...errors, ...warnings]) console.error(issue);
    console.log(`文档检查共 ${pages} 页，${errors.length} 项错误，${warnings.length} 项提醒`);
    if (errors.length) process.exitCode = 1;
  }
}
