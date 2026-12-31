import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import {
  COMMIT_TYPES, REQUIRED_SECTIONS, SAMPLE_COMPLIANT_MESSAGE as example,
  normalizeCommitMessage, validateCommitMessage as validate,
} from './validate-commit-msg.mjs';

test('接受模块名、行内正文与实际共同作者，纯人工提交可省略署名', () => {
  for (const type of COMMIT_TYPES) {
    const msg = example.replace('fix(tabs)', `${type}(desktop/api-kit.v1_UI)`);
    assert.deepEqual(validate(msg), { ok: true });
  }
  const signed = example.replace('关联：\n无', '关联：#42') + '\nCo-Authored-By: Test <test@example.org>\n';
  assert.ok(validate(signed).ok);
});

test('拒绝空白、单行提交和无效标题', () => {
  assert.equal(validate(' #\n').ok, false);
  assert.match(validate('feat(ui): 显示连接耗时').errors.join(' '), /禁止无正文的单行/);
  for (const subject of [
    'feat: 缺少范围', 'misc(ui): 未知类型', 'fix(): 空范围', 'fix(ui):',
    'fix(ui): WIP', 'fix(ui): 完善', 'docs(ui): 说明响应字段。', 'feat(ui): 支持搜索.',
  ]) {
    assert.equal(validate(example.replace(/^[^\n]+/, subject)).ok, false, subject);
  }
});

test('节名、空白行和署名都不能充当缺失的正文', () => {
  for (const name of REQUIRED_SECTIONS) {
    const removed = example.replace(`${name}：`, `${name}:`);
    assert.match(validate(removed).errors.join(' '), new RegExp(name));
    const blank = REQUIRED_SECTIONS.map(n => n + '：' + (name === n ? '\n  ' : '有内容'));
    const msg = ['fix(ui): 调整标签位置', '', ...blank, 'Co-Authored-By: Test'].join('\n');
    assert.match(validate(msg).errors.join(' '), new RegExp(name));
  }
});

test('忽略 Git 注释并兼容 Windows 换行', () => {
  const text = example.replaceAll('\n', '\r\n') + '# 提交说明\r\n\r\n';
  assert.equal(normalizeCommitMessage(text), example.trimEnd());
  assert.equal(validate('# comment\r\n').ok, false);
  assert.ok(validate(text).ok);
});

test('豁免 Git 自动生成的合并、撤销与压缩说明', () => {
  for (const subject of ['Merge branch main', 'Revert "fix"', 'fixup! fix(api): x', 'squash! y']) {
    assert.ok(validate(subject).ok);
  }
  for (const subject of ['Merged', 'Reverted', 'fixup', 'squash']) assert.equal(validate(subject).ok, false);
});

test('命令行从标准输入或文件读取，非法输入返回非零退出码', t => {
  const script = fileURLToPath(new URL('./validate-commit-msg.mjs', import.meta.url));
  const run = (args, input = '') => spawnSync(process.execPath, [script, ...args], { input, encoding: 'utf8' });
  const dir = mkdtempSync(join(tmpdir(), 'apikit-commit-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const file = join(dir, '提交 说明');
  const sample = run(['--sample']);
  assert.equal(sample.status, 0);
  assert.equal(sample.stdout, example);
  assert.equal(run([], sample.stdout).status, 0);
  assert.equal(run(['-'], 'fix(ui): 缺少说明').status, 1);
  assert.equal(run([file]).status, 1);
  writeFileSync(file, example);
  assert.equal(run([file]).status, 0);
  writeFileSync(file, 'docs(api): 缺少正文');
  const bad = run([file]);
  assert.equal(bad.status, 1);
  assert.match(bad.stderr, /禁止无正文的单行/);
});
