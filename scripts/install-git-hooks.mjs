import { execFileSync } from 'node:child_process';
import { chmodSync, existsSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const root = new URL('../', import.meta.url);
const hook = new URL('.githooks/commit-msg', root);
if (!existsSync(new URL('.git', root)) || !existsSync(hook)) {
  console.error('请在包含 .githooks/commit-msg 的 ApiKit Git 工作区运行。');
  process.exitCode = 1;
} else {
  if (process.platform !== 'win32') chmodSync(hook, 0o755);
  execFileSync('git', ['config', '--local', 'core.hooksPath', '.githooks'], {
    cwd: fileURLToPath(root),
    stdio: 'inherit',
  });
  console.log('已为当前仓库启用 .githooks/commit-msg。');
}
