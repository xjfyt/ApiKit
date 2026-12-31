# 开发验证

> **对应代码**
> - `.github/workflows/ci.yml` — 平台和仓库检查
> - `src/cloud/integration.rs`、`crates/apikit-server/tests/`、`web/tests/` — 桌面配对、协作接口和网页交互
> - `src/tests.rs` — 本机回环请求与整窗渲染
> - `src/response/budget/tests.rs` — 后台布局与数据保留测试
> - `scripts/check-docs.mjs` — 文档结构和链接
> - `scripts/check-public-api-docs.mjs` — 公共入口登记
> - `scripts/validate-commit-msg.mjs` — 提交说明检查
>
> **维护提示** — 平台矩阵、测试变量、校验入口和交互验收要求改变时更新。
> **最后验证** — 2027-01-01

## 一、准备工作区

桌面端使用 Rust 1.97.1。仓库检查使用 Node.js 20 及以上和 npm，无第三方 npm 依赖。首次配置执行 `npm run git:hooks:install`。该命令为当前仓库设置 `core.hooksPath`，已有自定义钩子的工作区应先核对设置。

## 二、检查实现与文档

从仓库根目录运行以下命令。`APIKIT_HOME` 指向独立测试目录。Windows 的 PowerShell 设置见[构建与验收](../06-build/01-windows.md)。

```sh
export APIKIT_HOME="$PWD/target/qa/test-home"
mkdir -p "$APIKIT_HOME"
cargo fmt --all -- --check
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
npm test
npm run docs:check:strict
git diff --cached --check
```

以本次修改开始前的提交替换 `<base>`，运行 `node scripts/check-public-api-docs.mjs --base <base>`。本地脚本核对工作树，CI 使用推送前或合并目标的提交。命令入口、工具清单和协议版本检查之外，参数、权限与返回语义还需依靠 [MCP 测试和接入验证](../04-modules/04-mcp.md)。

## 三、核对界面和响应生命周期

1. 使用空目录运行示例商店，在 1350 × 850 与 980 × 660 下核对深浅色、搜索、拖动和文本选取。检查缩小窗口后当前标签的关闭按钮可见。
2. 依照[响应调试](../04-modules/02-responses.md)发送两个本机示例，拖动回放并切换对照。确认回放不增加请求历史。取消清理后结果应保留，确认后其他符合条件的响应被清理。
3. 需要离屏截图时预先创建空目录，将 `APIKIT_SNAPSHOTS` 指向该目录再运行工作区测试。使用合成项目，复核后仅选择正式文档插图更新[资源索引](../assets/README.md)。
4. 桌面端的输入法、系统剪贴板、Dock、文件对话框和多屏缩放需要在各平台单独验收。离屏图片不含系统窗口按钮。
5. 在新建的示例商店运行「商店回归」，核对 7 次请求，以及「单价复查」中的跳过和重复记录。确认本机回环地址后再启用 1 分钟定时，修改环境时应停止计划。重启应用后不得自动发送。
6. 用「本机回显」检查 WebSocket 和 Socket.IO 的连接、发送、筛选与断开。生成 GraphQL、MCP 草稿时检查地址、正文、会话字段，确认生成草稿不增加发送历史。
7. 在 Params 给路径变量添加赋值并启用，核对 URL 模板不变。用键盘和鼠标选择 JSON 补全项，切换输入法时检查候选不会覆盖正在输入的文字。用包含数组、引用和附加约束的样本检查字段树应用与放弃两条路径。
8. 在步骤列表拖动和取消排序，核对条件组随步骤移动。开启两场景并发，核对失败停发、主动取消、报告顺序和下一次默认串行。用同名不同标识的场景验证趋势不会合并。
9. 在「创建订单 → 设计」分别校验请求和响应，将 `qty` 从数字换为字符串，核对报错只含路径和类型。检查实时文档、整页预览、返回设计和发送后的响应切换。关联项目模型后生成请求代码，公开字段应保留，私密字段应遮蔽。
10. 运行「分支与循环」，核对 8 条通过、4 条跳过，两个轮次均可定位。修改模型后检查已确认的定时任务停止。分别检查小窗口深色流程图、点击节点、重排保护及超限时阻止发送。

## 四、协作与隔离验证

`npm test` 包含 `npm run test:web`。网页测试使用 Node.js 内置测试器，覆盖各工作区的状态、渲染与事件逻辑。工作区 Rust 测试包括随机回环端口上的桌面配对、发布、网页修改、旧版写入冲突和本机更新，使用合成数据与隔离库。

按[网页端配置](../03-config/02-cloud.md)启动独立服务，以两位合成用户验证只读、编辑、移除权限和重新登录。确认未配置执行来源时仍能编辑资源，且无法发起线上请求。在网页「设计」校验已脱敏示例，核对版本不匹配和只读用户无法提交。切换流程图并从 ELSE 节点回到规则编辑。修改网页资源后需重新构建服务。OIDC 合成签名测试不覆盖实际身份提供商、TLS 终止或公开部署。

在独立项目将第二位用户改为执行者，核对只能运行已保存版本。由负责人检查项目审计和版本差异。用未编辑的桌面副本拉取变化，再在桌面和网页分别编辑，核对版本冲突保留本地内容。运行时不要连接日常使用的项目。

## 五、重复收取测试

```sh
APIKIT_STRESS_ROUNDS=800000 cargo test --locked -p apikit --bin apikit \
  response::budget::tests::repeated_receives_keep_background_layouts_bounded -- --exact
```

该测试轮流替换 24 个标签的合成响应，核对布局数量、正文一致性与重复字节释放。可在运行中采样测试进程的常驻内存。测试不启动桌面窗口，不覆盖长连接、视频解码或数小时连续操作。
