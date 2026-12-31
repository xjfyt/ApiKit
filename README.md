# ApiKit

> **维护提示** — 工作台入口、平台支持、构建命令、文档分区和公开接口变化时更新。
> **最后验证** — 2026-12-31（macOS 本机开发预览与合成示例）

<img src="./assets/ApiKit.png" width="88" alt="ApiKit 深蓝色互锁接口图标">

[![Desktop CI](https://github.com/xjfyt/ApiKit/actions/workflows/ci.yml/badge.svg)](https://github.com/xjfyt/ApiKit/actions/workflows/ci.yml) · [文档中心](./docs/README.md) · [操作指南](./docs/02-getting-started/01-workbench.md) · [公开接口](./docs/01-overview/02-public-api-catalog.md)

ApiKit 是用 Rust 和 CPUI 编写的本地 API 工作台，支持 macOS 与 Windows。可在同一窗口编辑请求、调试响应、维护接口文档和运行测试。项目保存在本机 SQLite 中，无须登录。当前为 **0.1.0 开发预览**，不提供云同步或内置 AI。

![调试本机示例商店的商品详情](./docs/assets/screenshots/workbench.png)

[深色工作台](./docs/assets/screenshots/dark.png) · [设置导航](./docs/assets/screenshots/settings.png) · [外观与布局](./docs/assets/screenshots/appearance.png)

## 一、第一次运行

需要 Rust 1.97.1 和本机的 C 编译工具链。macOS 使用 Xcode Command Line Tools，Windows 使用 MSVC 与 Windows SDK，参见 [Windows 开发与验收](./docs/06-build/01-windows.md)。首次构建需要下载 Cargo 依赖。仓库内包含完整的 [CPUI 源码与资源](./docs/04-modules/01-cpui.md)，可独立构建。

```sh
git clone https://github.com/xjfyt/ApiKit.git
cd ApiKit
cargo run --locked --release
```

在 macOS 上也可以使用 `./scripts/preview-macos.sh`。它将开发预览放在 `target/preview` 下，使用本机临时签名并打开窗口，不写入应用程序目录。

首次打开「示例商店」，选择「商品详情」并点「发送」，即可看到状态、耗时和断言结果。示例服务在本机运行。按 ⌘ K 或 Ctrl K 搜索接口、目录、测试场景和设置。完整操作见[工作台使用指南](./docs/02-getting-started/01-workbench.md)。

## 二、请求与调试

| 工作区 | 已支持 |
| --- | --- |
| 接口管理 | 项目、多级目录、批量移动与复制、全局搜索、标签排序、草稿与固定、可拖动分栏、接口设计与文档预览 |
| HTTP(S) | Query 与 URL 双向编辑、重复参数、Headers、Cookies、鉴权、JSON、文本、表单、文件、超时、取消及同源跳转 |
| 响应 | JSON 折叠、文本选区与字段菜单、原文、响应头、Cookie、实际请求、查找、复制、保存和从字段生成断言或提取规则 |
| 自动化 | 前置赋值、等待、响应断言、变量提取、串行步骤、CSV / JSON 数据驱动、停止、失败筛选和报告摘要导出 |
| 迁移 | [cURL 导入预览](./docs/assets/screenshots/curl.png)、脱敏 cURL 导出、OpenAPI 3.0 / 3.1 JSON、Postman Collection 2.1 JSON、ApiKit 项目 JSON 导入导出 |

### 1、请求代码

发送后切换到「实际请求」，选择语言和客户端即可复制发送时的脱敏快照。请求参数栏中的 `</>` 可预览当前草稿。[生成示例](./docs/assets/screenshots/code-light.png) · [代码和快捷键](./docs/02-getting-started/01-workbench.md)

### 2、模型输出与流式回放

在「模型响应」中发送「Responses · 流式」。正文与 SSE 并排显示，结束后可拖动时间轴或逐条回放。另一个标签发送「Anthropic · JSON」后即可[并排对比](./docs/assets/screenshots/duel.png)正文、首 Token、总耗时和用量。

![回放本机 Responses 示例](./docs/assets/screenshots/replay.png)

支持识别 Chat Completions、Responses、Anthropic Messages 和 Gemini，以及部分 Agent、决策、图片和视频结果。查看[协议、计时口径与限制](./docs/04-modules/02-responses.md)。

## 三、本地数据与工具

通过 `APIKIT_HOME` 指定[独立数据目录](./docs/03-config/01-local-data.md)。使用 [MCP 与 Skill](./docs/04-modules/04-mcp.md) 连接外部客户端。`apikit --mcp` 使用 stdio，默认仅开放 6 个只读工具。写入与联网分别授权。

当前聚焦 HTTP(S)，默认直连。暂不支持 WebSocket、gRPC、任意脚本、OpenAPI YAML 和 PowerShell / CMD 版 cURL。JSON 字段路径支持对象键和数组下标。响应最多保留 64 MiB，文本解码预览上限为 8 MiB。每次自动化执行最多 10,000 步。重跑使用当前已保存的接口定义和当前环境。

两端共用布局、颜色、图标和控件。macOS 使用原生窗口材质，Windows 使用 CPUI 绘制玻璃层与系统窗口阴影。窗口按钮、系统字体及原生背景效果随平台变化。

## 四、开发与测试

按[开发验证](./docs/05-maintenance/01-validation.md)执行 Rust 测试和界面核对。提交前请阅读[文档与提交规范](./docs/00-doc-rules.md)。Node.js 20 及以上用于仓库校验，运行桌面程序无需 Node.js。

```sh
npm run git:hooks:install
npm run docs:check:strict
cargo fmt --all -- --check
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
```

[项目架构](./docs/01-overview/01-architecture.md) · [GPL-3.0-or-later](./LICENSE) · [第三方声明](./NOTICE) · [图标设计](./docs/04-modules/03-icon.md) · [语言标志来源](./assets/clients/README.md)
