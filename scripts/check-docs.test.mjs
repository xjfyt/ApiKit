import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import test from 'node:test';
import { auditDocs } from './check-docs.mjs';

const header = '# 样例\n\n> **维护提示** — 变更时更新\n> **最后验证** — 2026-12-31\n';
const page = 'docs/01-overview/01-architecture.md';

function setup(t, sample) {
  const root = realpathSync(mkdtempSync(join(tmpdir(), 'apikit-docs-')));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const write = (path, content) => {
    mkdirSync(dirname(join(root, path)), { recursive: true });
    writeFileSync(join(root, path), content);
  };
  write('README.md', header + '[文档中心](docs/README.md)');
  write('docs/00-doc-rules.md', header);
  write('docs/README.md', header + '[规范](00-doc-rules.md) [模块](01-overview/01-architecture.md#入口)');
  write('src/main.rs', '');
  write(page, header + '> **对应代码** — `src/main.rs`\n' + sample);
  return { root, write };
}

test('编号在新章节下重置，跳过代码块内标题和链接', t => {
  const { root } = setup(t, '## 一、标题\n### 1、入口\n#### （1）说明\n##### ①、细节\n'
    + '~~~md\n## 例子\n[示意](missing)\n~~~\n## 二、另一章\n### 1、入口\n');
  assert.deepEqual(auditDocs(root, true), { errors: [], warnings: [], pages: 4 });
});

test('普通模式提醒，严格模式拒绝不连续编号、失效代码路径及错误元数据', t => {
  const { root, write } = setup(t, '## 二、错号\n#### （1）跳级\n`src/missing.rs`\n```\n```');
  write('docs/00-doc-rules.md', '# 规范\n> **最后验证** — 2026-02-30\n');
  const result = auditDocs(root);
  assert.deepEqual(result.errors, []);
  const strict = auditDocs(root, true);
  assert.deepEqual(strict.errors, result.warnings);
  for (const pattern of ['一、', '跳到 H4', 'missing.rs', '维护提示', '有效日期', '缺少语言']) {
    assert.ok(strict.errors.some(issue => issue.includes(pattern)), pattern);
  }
});

test('拒绝失效、绝对、越界的链接和未编号文档', t => {
  const { root, write } = setup(t, '[甲](file:///tmp/foo) [乙](%2e%2e/%2e%2e/../outside) <img src="bad.png">');
  write('docs/04-module/not_valid.md', header);
  const { errors } = auditDocs(root);
  assert.equal(errors.filter(s => s.includes('无效仓库链接')).length, 3);
  assert.ok(errors.some(s => s.includes('连续编号')));
  assert.ok(errors.some(s => s.includes('not_valid.md')));
});
