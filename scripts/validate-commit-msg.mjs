// docs/00-doc-rules.md §八。钩子、终端和测试共用同一套检查。
import { readFileSync, realpathSync } from 'node:fs';
import { text } from 'node:stream/consumers';
import { pathToFileURL } from 'node:url';

export const COMMIT_TYPES = [
  'feat', 'fix', 'hotfix', 'refactor', 'arch', 'perf', 'security', 'docs',
  'ops', 'infra', 'chore', 'research', 'ai', 'revert', 'test', 'build',
];
export const REQUIRED_SECTIONS = ['原因', '事项', '关联', '改动', '验证'];
const heading = new RegExp(`^(${REQUIRED_SECTIONS.join('|')})：(.*)$`);
const vague = new Set(['update', 'fix', 'wip', 'tmp', '修改', '更新', '调整', '优化', '完善']);

export const SAMPLE_COMPLIANT_MESSAGE = `fix(tabs): 缩小窗口后保持当前标签可见

原因：
窗口变窄时当前标签会移出可视区域，难以确认正在调试的请求。
事项：
请求标签导航
关联：
无

改动：
- 标签栏：在可用宽度变化时重新定位当前标签。
- 回归测试：覆盖窄窗口和多标签切换。

验证：
cargo test --locked -p apikit --bin apikit 通过。
`;

export function normalizeCommitMessage(raw) {
  return String(raw ?? '').split(/\r\n?|\n/).filter(line => !line.startsWith('#')).join('\n').trimEnd();
}

export function isExemptCommit(message) {
  return /^(?:(?:Merge|Revert)(?:\s|$)|(?:fixup|squash)!)/.test(message.split('\n', 1)[0].trim());
}

export function validateCommitMessage(raw) {
  const message = normalizeCommitMessage(raw);
  if (!message) return { ok: false, errors: ['提交说明为空。'] };
  if (isExemptCommit(message)) return { ok: true };
  const [subject, ...body] = message.split('\n');
  const errors = [];
  const match = /^([a-z]+)\([a-z0-9][a-z0-9_./-]*\):\s*(.+)$/i.exec(subject.trim());
  if (!match || !COMMIT_TYPES.includes(match[1])) {
    errors.push('标题应为「type(scope): 中文摘要」，请检查类型和模块名称。');
  } else {
    const summary = match[2];
    if (vague.has(summary.toLowerCase())) errors.push('标题过于笼统，请说明改动对象和结果。');
    if (/[.。．]$/.test(summary)) errors.push('标题末尾请省略句号。');
  }

  if (!body.length) errors.push('禁止无正文的单行提交。');
  // 逐行识别节名，避免空白行把下一节标题或共同作者误作正文。
  const sections = new Map();
  let current;
  for (const line of body) {
    if (/^Co-Authored-By:/i.test(line)) break;
    const section = heading.exec(line);
    if (section) {
      current = section[1];
      sections.set(current, Boolean(section[2].trim()));
    } else if (current && line.trim()) {
      sections.set(current, true);
    }
  }
  for (const name of REQUIRED_SECTIONS) {
    if (!sections.has(name)) errors.push(`请补充「${name}」小节，节名后用全角冒号。`);
    else if (!sections.get(name)) errors.push(`「${name}」小节不能为空。`);
  }
  return errors.length ? { ok: false, errors } : { ok: true };
}

async function check(file) {
  if (file === '--sample') return process.stdout.write(SAMPLE_COMPLIANT_MESSAGE);
  // npm 转发的管道可能暂时没有数据，异步等待读取结束。
  const input = file && file !== '-' ? readFileSync(file, 'utf8')
    : process.stdin.isTTY ? '' : await text(process.stdin);
  const result = validateCommitMessage(input);
  if (!result.ok) {
    console.error(result.errors.join('\n'));
    console.error('详见 docs/00-doc-rules.md §八。运行 npm run commit:check -- --sample 查看示例。');
    process.exitCode = 1;
  }
}

if (process.argv[1] && process.argv[1] !== '-' && pathToFileURL(realpathSync(process.argv[1])).href === import.meta.url) {
  try {
    await check(process.argv[2]);
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
