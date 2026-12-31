import { execFileSync } from 'node:child_process';
import { readdirSync, readFileSync } from 'node:fs';
import { posix, resolve, sep } from 'node:path';
import { fileURLToPath } from 'node:url';
import { localPath, repo } from './check-docs.mjs';

const quoted = s => [...s.matchAll(/"([^"]+)"/g)].map(m => m[1]);
const mentions = (text, name) => text.includes('`' + name + '`');

// Only the argument dispatch in main.rs belongs to the public CLI.
// Changing how the desktop handles a mouse click does not change that interface.
export function cliDispatch(main) {
  const dispatch = main.match(/^    match std::env::args\(\)[\s\S]*?^    \}/m);
  if (!dispatch) throw new Error('无法识别命令行入口，请复核参数分派规则');
  return dispatch[0].replaceAll('\r\n', '\n');
}

// ApiKit registers API and login routes with literal Axum paths and named
// handlers. Reject unsupported handler syntax rather than dropping a verb.
export function serverRoutes(code) {
  const routes = [];
  const source = code.replace(/^\s*\/\/.*$/gm, '');
  for (const match of source.matchAll(/\.route\s*\(\s*"(\/(?:api|auth)\/[^"]*)"/g)) {
    const path = match[1];
    let rest = source.slice(match.index + match[0].length);
    let separator = ',';
    do {
      const handler = rest.match(/^\s*([,.])\s*(get|post|put|patch|delete|head|options|trace)\s*\(\s*[\w:]+\s*,?\s*\)/);
      if (!handler || handler[1] !== separator) throw new Error(`无法识别服务端路由 ${path}，请复核方法和处理函数`);
      routes.push(handler[2].toUpperCase() + ' ' + path);
      rest = rest.slice(handler[0].length);
      separator = '.';
    } while (!/^\s*,?\s*\)/.test(rest));
  }
  return routes;
}

function baseline(root, revision) {
  if (!revision || revision.startsWith('-')) throw new Error('请指定可验证的基准提交');
  const git = (...args) => execFileSync('git', args, { cwd: root, encoding: 'utf8' });
  const id = git('rev-parse', '--verify', '--end-of-options', revision + '^{commit}').trim();
  const paths = new Set([
    ...git('diff', '--no-renames', '--name-only', '-z', id, '--').split('\0'),
    ...git('ls-files', '--others', '--exclude-standard', '-z').split('\0'),
  ]);
  // A newly added CLI is always a change, even without a readable previous file.
  if (paths.has('src/main.rs') && git('ls-tree', '--name-only', id, '--', 'src/main.rs')) {
    const previous = git('show', id + ':src/main.rs');
    if (cliDispatch(previous) === cliDispatch(readFileSync(resolve(root, 'src/main.rs'), 'utf8'))) {
      paths.delete('src/main.rs');
    }
  }
  return paths;
}

export function auditApi(root, changed = null) {
  const errors = [];
  const read = name => {
    const path = typeof name === 'string' && !name.split(/[\\/]/).includes('..') && localPath(root, name);
    if (!path) throw new Error(`登记路径无效 ${name}`);
    return readFileSync(path, 'utf8');
  };
  const manifest = JSON.parse(read('scripts/public-api-docs-manifest.json'));
  if (manifest.schemaVersion !== 1 || !Array.isArray(manifest.surfaces)) throw new Error('公共接口清单格式错误');
  const catalog = read(manifest.catalog);
  const ids = new Set();
  const compare = (label, actual, expected, document) => {
    if (!Array.isArray(expected) || !actual.length) throw new Error(`无法读取 ${label}`);
    if (new Set(expected).size !== expected.length || new Set(actual).size !== actual.length) errors.push(`${label} 重复登记`);
    for (const key of actual) {
      if (!expected.includes(key)) errors.push(`${label} 未登记 ${key}`);
      if (document && !mentions(document, key)) errors.push(`${label} 文档缺少 ${key}`);
    }
    for (const key of expected) if (!actual.includes(key)) errors.push(`${label} 已移除或更名 ${key}`);
  };
  for (const item of manifest.surfaces) {
    const { id, sources, docs } = item;
    if (ids.has(id) || !mentions(catalog, id)) errors.push(`导航未列出入口或清单重复 ${id}`);
    ids.add(id);
    for (const key of ['id', 'title', 'stability', 'transport', 'owner']) {
      if (typeof item[key] !== 'string' || !item[key].trim()) errors.push(`${id} 缺少 ${key}`);
    }
    if (!Array.isArray(sources) || !sources.length || !Array.isArray(docs) || !docs.length) {
      throw new Error(`${id} 缺少实现或说明`);
    }
    const code = sources.map(read).join('\n');
    const text = docs.map(read).join('\n');
    const targets = id === 'skill' ? [...docs, ...sources] : docs;
    for (const target of targets) {
      if (target === manifest.catalog) continue;
      const link = posix.relative(posix.dirname(manifest.catalog), target);
      if (!catalog.includes('](' + link + ')')) errors.push(`导航缺少链接 ${link}`);
    }
    if (changed && sources.some(s => changed.has(s)) && !docs.some(d => changed.has(d))) {
      errors.push(`${id} 实现已变更，请同步 ${docs.join(' 或 ')}`);
    }
    if (id === 'cli') {
      const patterns = [...cliDispatch(code).matchAll(/Some\(([^)]*)\)\s*=>/g)];
      compare('命令行参数', patterns.flatMap(m => quoted(m[1])), item.options, catalog);
    }
    if (id === 'mcp') {
      const tools = [...code.matchAll(/^\s*register\(\s*"([^"]+)"/gm)].map(m => m[1]);
      compare('MCP 工具', tools, item.tools, text);
      const versions = quoted(code.match(/const VERSIONS:[^=]*=\s*\[([^\]]+)\]/)?.[1] ?? '');
      compare('MCP 协议版本', versions, item.protocolVersions);
      if (versions[0] !== item.protocolVersions[0]) errors.push('MCP 默认协议版本变化，请复核兼容性');
    }
    if (id === 'server') {
      // Discover new router modules even before they appear in the manifest.
      const dir = 'crates/apikit-server/src';
      const routes = [];
      for (const file of readdirSync(localPath(root, dir), { recursive: true })) {
        const path = dir + '/' + file.split(sep).join('/');
        if (!path.endsWith('.rs') || /\/tests(?:\.rs|\/)/.test(path)) continue;
        const found = serverRoutes(read(path));
        if (found.length && !sources.includes(path)) errors.push(`服务端路由文件未登记 ${path}`);
        routes.push(...found);
      }
      // The catalog is the HTTP reference. A route mentioned incidentally in
      // the deployment guide cannot stand in for the catalog entry.
      compare('服务端路由', routes, item.routes, catalog);
    }
    if (id === 'skill' && !/^name:\s*apikit\s*$/m.test(code)) errors.push('Skill 入口名称与 apikit 不符');
  }
  for (const id of ['cli', 'mcp', 'skill', 'server']) if (!ids.has(id)) errors.push(`缺少公共入口 ${id}`);
  return errors;
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    const args = process.argv.slice(2);
    if (args.length && !(args.length === 2 && args[0] === '--base')) {
      throw new Error('用法  node scripts/check-public-api-docs.mjs [--base <commit>]');
    }
    const errors = auditApi(repo, args.length ? baseline(repo, args[1]) : null);
    if (errors.length) {
      console.error(errors.join('\n'));
      process.exitCode = 1;
    } else {
      console.log(`公共入口、命令参数、MCP 工具与协议版本、服务端路由检查通过${args.length ? '，已核对基准提交与文档变更' : ''}。运行兼容性请另行测试。`);
    }
  } catch (err) {
    console.error(err.message);
    process.exitCode = 1;
  }
}
