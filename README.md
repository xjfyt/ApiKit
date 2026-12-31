<p align="center"><img src="assets/ApiKit.png" width="100" alt="ApiKit"></p>

<h1 align="center">ApiKit</h1>
<p align="center">面向 macOS 与 Windows 的本地 API 工作台 · Rust + CPUI</p>

[![Desktop CI](https://github.com/xjfyt/ApiKit/actions/workflows/ci.yml/badge.svg)](https://github.com/xjfyt/ApiKit/actions/workflows/ci.yml)

在同一窗口中编辑请求、调试响应、维护接口文档和运行测试场景。项目存储在本机 SQLite 中。无须登录，无云同步，没有内置模型或 AI 服务。当前为 **0.1.0 开发预览**。

![ApiKit 调试本机示例商店中的商品详情，响应状态 200，两个断言通过](docs/images/workbench.png)

在「设置 → 外观与布局」选择跟随系统、浅色或深色，还可以单独开关玻璃效果和界面动效。首次启动时读取系统的减少动态效果偏好。之后，设置会随本机工作区保存。

[深色工作台](docs/images/dark.png) · [设置导航](docs/images/settings.png) · [外观与布局](docs/images/appearance.png)

设置的左侧导航分为「项目设置」和「应用设置」。选择基本设置、环境与会话、项目数据、外观与布局、快捷键或代理与证书，右侧显示对应详情。

## 第一次运行

需要 Rust 1.97.1 和本机的 C 编译工具链。macOS 使用 Xcode Command Line Tools，Windows 使用 MSVC 与 Windows SDK，参见 [Windows 开发与验收](docs/windows.md)。首次构建需要下载 Cargo 依赖。仓库内包含完整的 [CPUI 源码与资源](docs/cpui.md)，可独立构建。

```sh
git clone https://github.com/xjfyt/ApiKit.git
cd ApiKit
cargo run --locked --release
```

在 macOS 上也可以使用 `./scripts/preview-macos.sh`。它将开发预览放在 `target/preview` 下，使用本机临时签名并打开窗口，不写入应用程序目录。

1. 打开「示例商店 → 商品详情」，点「发送」。初始响应标有「响应示例」，发送后会显示实际状态、耗时、大小和断言结果。
2. 打开左栏「测试 → 报价校验」，点「运行」并核对目标。三个步骤依次查询列表、提取商品编号、读取价格和计算报价。展开报告可查看各项检查。
3. 点击顶部项目名新建自己的项目。通过右上角的环境管理设置 `baseUrl`，请求地址可写成 `{{baseUrl}}/items/42`。切换到自己的接口前请核对请求方法和目标环境。

示例服务只监听 `127.0.0.1` 的临时端口，随桌面进程退出。内含 8 个商店接口、6 个模型响应示例和 8 个可视化示例，写操作只返回模拟结果。示例环境的 `baseUrl` 在启动时更新，建议把自己的服务地址放在新环境或新项目里。

![本地场景运行报告](docs/images/report.png)

## 请求与调试

| 工作区 | 已支持 |
| --- | --- |
| 接口管理 | 项目、目录、搜索、多标签、草稿、固定标签、可拖动分栏、接口设计与文档预览 |
| HTTP(S) | Query 与 URL 双向编辑、重复参数、Headers、Cookies、鉴权、JSON、文本、表单、文件、超时、取消及同源跳转 |
| 响应 | 格式化 JSON、原文、响应头、Cookie、实际请求、查找、复制、保存和从字段生成断言或提取规则 |
| 自动化 | 前置赋值、等待、响应断言、变量提取、串行步骤、CSV / JSON 数据驱动、停止、失败筛选和报告摘要导出 |
| 迁移 | [cURL 导入预览](docs/images/curl.png)、脱敏 cURL 导出、OpenAPI 3.0 / 3.1 JSON、Postman Collection 2.1 JSON、ApiKit 项目 JSON 导入导出 |

从浏览器复制 Bash 格式的 cURL，直接贴入地址栏或打开「导入 cURL」。程序只解析文本。确认后会创建一份未发送的草稿，本地附件需要手动重新选择。

### 模型输出、耗时和对比

打开「示例商店 → 模型响应 → Responses · 流式」，点「发送」。左侧逐段渲染 Markdown，右侧显示每条 SSE 的时间、类型和数据。拖动分隔线调整宽度，点击事件检查 JSON，点「SSE 分屏」可收起或恢复事件流。支持自动识别 Chat Completions、Responses、Anthropic Messages 和 Gemini generateContent。点击「耗时」查看连接、DNS、响应头、首块、首 Token、读取及总耗时。重复发送可在同一标签中对比两次结果。

[阅读协议、计时口径和预览限制](docs/responses.md) · [响应对比](docs/images/compare.png)

![模型响应](docs/images/model.png)

### Agent、决策与媒体

打开「示例商店 → 可视化示例」。这组请求使用本机固定回复，不需要密钥。

| 示例 | 试一试 |
| --- | --- |
| [Agent · 查库存](docs/images/agent.png) | 打开 Agent 标签，核对工具参数与输出，点击事件编号跳转到首次出现该步骤的 SSE |
| [System One · 库存评估](docs/images/systemone.png) | 对照多题选择、评分和是非概率，展开候选分布 |
| 决策 · 补货建议 | 查看建议、原因、置信度与候选分数 |
| [图片 · 生成图标](docs/images/images.png) | 切换图片、放大预览或保存原图 |
| 视频 · 生成进度、查看结果、获取样片 | 查看任务状态，按需打开下一条 GET 草稿，手动发送后可保存并播放本机样片 |
| [SSE · 订单物流](docs/images/events-expanded.png) | 跟随物流更新，查看单条事件的原始数据与格式化结果 |

在 Body 中选择 JSON 可使用括号配对、自动缩进、折叠和错误定位。Tab 增加缩进，Shift + Tab 减少缩进。超过 512 KiB 时保留基础编辑，暂停实时语法分析。

### 生成客户端代码

发送后切换到底部「实际请求」，或点响应工具栏中的「请求代码」。在上方编辑地址、参数或环境时，下方仍保留发送时的脱敏快照。展开「请求详情」可查看请求摘要。

![实际请求下的语言图标与客户端选择](docs/images/code-light.png)

- 横向标签可以选 Shell、Python、JavaScript、Node.js、Go、Java、C#、Swift、PHP、Rust、Kotlin、Ruby 或 HTTP。窗口较窄时，用两侧的翻页按钮或在语言栏滚动。未编辑文本时，可按左右键切换语言。
- Shell 提供 cURL、PowerShell 7+、HTTPie 与 GNU Wget。Python 提供 requests 和标准库 http.client。选择对应客户端后，点「复制代码」或按 ⌘ C / Ctrl C。自动换行只影响显示。
- 要预览当前编辑内容，点请求参数栏最右侧的 `</>`。下方会切到[草稿代码](docs/images/code.png)，随输入更新。点「上次发送」切回快照，或关闭草稿预览回到响应。查看与复制代码不会发送请求。
- [深色示例](docs/images/code-dark.png)展示 Python。运行示例前需自行准备相应客户端依赖。
- 已标记的私密变量、部分敏感字段、鉴权和 Cookie 会被替换为 `REPLACE_WITH_PRIVATE_VALUE`，会话 Cookie 不会带入。对外分享前仍需检查自定义字段和正文。
- 示例按初始请求生成，不复现后续跳转、客户端自动添加的头和脚本。附件和超出 512 KiB 限额的请求示例会给出提示。个别语言对重复请求头、特殊方法或 GET 正文存在限制，按面板提示处理。

### 常用快捷键

使用 macOS 的 ⌘ 或 Windows 的 Ctrl 加下列按键。

| 按键 | 功能 |
| --- | --- |
| T / N | 新建快捷请求 |
| L | 聚焦地址栏 |
| I / O | 导入 cURL / 项目文件 |
| Enter | 发送或停止请求，在测试页打开运行确认或停止场景 |
| S / W | 保存 / 关闭当前请求标签 |
| Shift + G | 在下方查看请求代码，优先使用上次发送的内容，没有响应时使用草稿 |
| F / B | 查找响应 / 切换侧栏 |

单按 Esc 可关闭弹层，或停止当前正在执行的请求或测试。

## 本地数据和外部工具

- 默认使用系统本地应用数据目录。使用 `APIKIT_HOME` 可以指定独立数据目录。导出项目时排除历史、运行报告和已识别的私密值。导入在新项目中进行。
- 私密环境变量、识别出的鉴权值及会话 Cookie 默认仅保存在内存。桌面端的环境管理器可手动将当前环境已启用并填写的私密变量保存到 macOS 钥匙串或 Windows 凭据管理器。点击「填入空值」可按名称填回当前环境的空白私密项。保存与忘记操作在点击「完成」时执行，继续编辑或切换环境会取消待执行的操作。保存会保留未填写的旧项，删除环境前如需清理请先忘记记录并点击完成。Windows 单条凭据受系统容量限制。
- [设置 → 代理与证书](docs/images/network.png) 支持直连、系统代理或指定不含账号密码的 HTTP(S) 代理。回环地址直连。可为一个 HTTPS 主机和端口配置额外 CA 或含未加密私钥的客户端 PEM。该目标使用独立直连连接池并保留 TLS 验证。仅将代理地址、目标和证书路径保存在本机桌面设置中。
- 普通字段存储在未加密的本地数据库中，请显式标记私密变量。保存原始响应和分享导出文件前，请自行检查自定义字段。
- 每个项目保留最近 30 天内最多 1,000 条请求历史和最多 100 份报告。历史重开为草稿，可能需要补全敏感值、附件或超出记录预算的正文。
- [MCP 接入指南](docs/mcp.md) 和 [ApiKit Skill](skills/apikit/SKILL.md) 供外部客户端使用。`apikit --mcp` 通过 stdio 提供 6 个默认只读工具。写入和联网分别授权，最多可用 12 个工具。桌面端可用「从本机重新载入」读取外部修改。

## 预览范围

当前聚焦 HTTP(S)，默认直连。暂不支持 WebSocket、gRPC、任意脚本、OpenAPI YAML 和 PowerShell / CMD 版 cURL。JSON 字段路径支持对象键和数组下标。响应最多保留 64 MiB，文本解码预览上限为 8 MiB。每次自动化执行最多 10,000 步。重跑使用当前已保存的接口定义和当前环境。

两端共用布局、颜色、图标和控件。macOS 使用原生窗口材质，Windows 使用 CPUI 绘制玻璃层与系统窗口阴影。窗口按钮、系统字体及原生背景效果随平台变化。

## 开发与测试

```sh
cargo fmt --all -- --check
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
```

测试使用合成数据和本机回环服务。设置 `APIKIT_SNAPSHOTS` 为已存在的输出目录可生成界面测试截图。上方图片来自桌面端同一套 CPUI 离屏渲染，未包含系统窗口按钮。

核心逻辑位于 [apikit-core](crates/apikit-core/src)，桌面工作台位于 [src](src)。许可为 [GPL-3.0-or-later](LICENSE)。上游代码和资源见 [NOTICE](NOTICE)，图标见 [设计记录](docs/icon.md) 和 [语言标志来源](assets/clients/README.md)。
