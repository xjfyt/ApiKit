import assert from 'node:assert/strict';
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import test from 'node:test';
import { repo } from './check-docs.mjs';
import { auditApi, cliDispatch, serverRoutes } from './check-public-api-docs.mjs';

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

function fixture(t) {
  const root = realpathSync(mkdtempSync(join(tmpdir(), 'apikit-contract-')));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const files = contract.surfaces.flatMap(s => [...s.sources, ...s.docs]);
  for (const name of new Set([manifest, contract.catalog, ...files])) {
    const path = join(root, name);
    mkdirSync(dirname(path), { recursive: true });
    copyFileSync(join(repo, name), path);
  }
  return root;
}

test('检测工具更名、文档遗漏、协议版本变化、清单重复和无效路径', t => {
  const root = fixture(t);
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

test('识别多行和链式路由，排除页面资源、注释和未支持的处理函数', () => {
  const code = `
    app.route("/", get(index))
      // .route("/api/removed", post(old))
      .route(
        "/api/projects/{id}",
        get(current)
          .put(projects::save),
      )
      .route("/auth/oidc/start", get(start))`;
  assert.deepEqual(serverRoutes(code), [
    'GET /api/projects/{id}', 'PUT /api/projects/{id}', 'GET /auth/oidc/start',
  ]);
  assert.throws(() => serverRoutes(code.replace('.put(', '.any(')), /无法识别服务端路由/);
});

test('核对服务端路径、方法、说明和清单之外的新模块', t => {
  const root = fixture(t);
  const dir = 'crates/apikit-server/src';
  const file = dir + '/users.rs';
  writeFileSync(join(root, file), read(file).replace('get(status)', 'post(status)'));
  writeFileSync(join(root, dir, 'extra.rs'), 'app.route("/api/new", get(new))');
  writeFileSync(join(root, contract.catalog), read(contract.catalog).replaceAll('POST /api/login', 'missing'));
  const errors = auditApi(root);
  for (const message of ['已移除或更名 GET /api/status', '未登记 POST /api/status',
    '文档缺少 POST /api/login', '未登记 GET /api/new', '文件未登记 ' + dir + '/extra.rs']) {
    assert.ok(errors.some(err => err.includes(message)), message);
  }
});

test('增量拉取和审计入口须在接口导航中可查，协议实现变化需复核云端说明', t => {
  const root = fixture(t);
  const routes = ['GET /api/projects/{id}/delta', 'GET /api/projects/{id}/audit', 'GET /api/admin/audit'];
  const guide = 'docs/03-config/02-cloud.md';
  for (const file of ['crates/apikit-core/src/cloud/delta.rs', 'crates/apikit-server/src/audit.rs']) {
    assert.ok(auditApi(root, new Set([file])).some(e => e.startsWith('server 实现已变更')));
    assert.deepEqual(auditApi(root, new Set([file, guide])), []);
  }
  const catalog = routes.reduce((text, path) => text.replaceAll(path, 'missing'), read(contract.catalog));
  writeFileSync(join(root, contract.catalog), catalog);
  writeFileSync(join(root, guide), read(guide) + routes.map(path => '\n`' + path + '`').join(''));
  const errors = auditApi(root);
  for (const route of routes) assert.ok(errors.includes('服务端路由 文档缺少 ' + route), route);
});
