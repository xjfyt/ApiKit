import assert from 'node:assert/strict';
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import test from 'node:test';
import { repo } from './check-docs.mjs';
import { auditApi, cliDispatch } from './check-public-api-docs.mjs';

const manifest = 'scripts/public-api-docs-manifest.json';
const read = name => readFileSync(join(repo, name), 'utf8');
const contract = JSON.parse(read(manifest));
const surface = id => contract.surfaces.find(s => s.id === id);

test('命令行检查忽略主窗口的无关改动，保留参数与分派变化', () => {
  const main = read('src/main.rs');
  assert.equal(cliDispatch(main), cliDispatch(main + '\nstruct AnotherWindow;'));
  assert.notEqual(cliDispatch(main), cliDispatch(main.replace('--mcp', '--other')));
  assert.throws(() => cliDispatch(''), /入口/);
});

test('接口变更需要同步对应文档，只有工具测试变更时不拦截', () => {
  for (const { id, sources, docs } of contract.surfaces) {
    const files = new Set(sources);
    assert.ok(auditApi(repo, files).some(err => err.startsWith(id + ' 实现已变更')));
    files.add(docs[0]);
    assert.deepEqual(auditApi(repo, files), []);
  }
  assert.deepEqual(auditApi(repo, new Set(['crates/apikit-core/src/mcp/tests.rs'])), []);
});

test('检测工具更名、文档遗漏、协议版本变化、清单重复和无效路径', t => {
  const root = realpathSync(mkdtempSync(join(tmpdir(), 'apikit-contract-')));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const files = contract.surfaces.flatMap(s => [...s.sources, ...s.docs]);
  for (const name of new Set([manifest, contract.catalog, ...files])) {
    const path = join(root, name);
    mkdirSync(dirname(path), { recursive: true });
    copyFileSync(join(repo, name), path);
  }
  const mcp = surface('mcp');
  const [protocol, tools] = mcp.sources;
  writeFileSync(join(root, protocol), read(protocol).replace(mcp.protocolVersions[0], '2099-01-01'));
  writeFileSync(join(root, tools), read(tools).replace('list_projects', 'renamed_tool'));
  writeFileSync(join(root, mcp.docs[0]), read(mcp.docs[0]).replaceAll('get_report', 'missing'));
  const broken = structuredClone(contract);
  broken.surfaces.push(surface('cli'));
  writeFileSync(join(root, manifest), JSON.stringify(broken));
  const errors = auditApi(root);
  for (const message of ['2099-01-01', 'renamed_tool', 'list_projects', 'get_report', '重复']) {
    assert.ok(errors.some(err => err.includes(message)), message);
  }
  broken.catalog = '../README.md';
  writeFileSync(join(root, manifest), JSON.stringify(broken));
  assert.throws(() => auditApi(root), /登记路径无效/);
});
