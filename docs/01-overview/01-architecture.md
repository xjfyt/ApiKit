# ApiKit 项目架构

> **对应代码**
> - `Cargo.toml` — 工作区和依赖边界
> - `src/main.rs` — 桌面与命令行入口
> - `src/workbench.rs` — 项目、标签、请求和场景生命周期
> - `crates/apikit-core/src/` — 数据模型、存储、传输和自动化
>
> **维护提示** — 工作区拆分、执行入口、请求生命周期或持久化边界变化时更新。
> **最后验证** — 2027-01-01

## 一、从入口定位实现

| 入口 | 职责 |
| --- | --- |
| `src/main.rs`、`src/view.rs` | 启动原生窗口，分发键鼠事件，协调布局、动效和重绘 |
| `src/projects.rs`、`src/sidepages.rs`、`src/resources.rs` | 本机项目列表、项目与全局偏好、模块、文档和模型编辑 |
| `src/library.rs`、`src/tabs.rs`、`src/palette.rs` | 组织项目内目录、工作标签和搜索命令 |
| `src/request.rs`、`src/response.rs`、`src/snippets.rs` | 编辑请求、查看返回数据和生成客户端代码 |
| `src/request/path.rs`、`src/completion.rs`、`src/schema.rs` | 从 URL 派生路径列表，在光标位置补全字段，独立编辑结构草稿 |
| `src/request/details/design.rs`、`src/request/details/preview.rs` | 草稿中的请求与响应结构、独立滚动的实时文档和整页预览 |
| `crates/apikit-core/src/contract.rs` | 共用 JSON 校验器，仅解析传入的项目模型，诊断省略正文值 |
| `src/automation/graph.rs`、`crates/apikit-core/src/runner/plan.rs` | 显示场景控制流，预检分支关系及循环边界，按行展开调用和等待预算 |
| `src/automation/drag.rs`、`src/automation/report/trend.rs` | 处理步骤拖动，在本机按场景标识查找历史报告 |
| `src/scheduler/batch.rs` | 限制同时运行的场景数，按编排顺序收集结果，区分套件总耗时和场景合计 |
| `src/mock.rs`、`src/mock/sample.rs`、`src/mock/server.rs` | 从已保存的接口生成本机响应快照，管理回环监听及内存记录。项目切换时释放监听器 |
| `src/protocol.rs`、`src/realtime.rs` | 组装 GraphQL 和 MCP HTTP 草稿，管理 WebSocket 和 Socket.IO 的独立会话 |
| `src/automation.rs`、`src/suites.rs`、`src/scheduler.rs`、`src/demo.rs` | 编辑步骤规则和测试套件，调度内存中的执行计划，提供本机示例 |
| `crates/apikit-core/src/` | 解析、发送和验证请求，执行场景，保存项目并提供 stdio 工具 |
| `src/cloud.rs`、`crates/apikit-core/src/cloud.rs` | 独立的同步连接、可共享快照、资源 ID 映射、增量版本检查和本机合并 |
| `crates/apikit-server/`、`web/` | Axum、独立 SQLite、用户和项目授权、审计记录、受限在线执行与内嵌网页 |

桌面界面依赖本仓[四个 CPUI 相关库](../04-modules/01-cpui.md)和本地资源。外部客户端从[公共接口导航](./02-public-api-catalog.md)进入。服务端在编译时嵌入网页资源。网页使用原生 JavaScript 模块，桌面和服务运行无需 Node.js，仓库校验与网页单测使用 Node.js。

## 二、一次发送如何更新窗口

1. 桌面端记录标签标识、请求票据和发送时的参数，后台任务执行网络请求。涉及结构的请求保留发送时的项目模型，用于响应校验、历史脱敏和请求代码。重新排序不会改变票据。
2. 流式响应按序解析。桌面预览队列只保留待处理的最新进度，最终响应经单独的完成事件更新。切换标签时后台任务可以继续完成。
3. 工作台按项目、标签和票据核对结果，以免过期事件写入其他标签。发送记录与[内存中的响应正文](../04-modules/02-responses.md)有不同生命周期。退出和项目切换时的本地保存范围见[本机数据](../03-config/01-local-data.md)。
4. 场景通过共用执行器判断 IF，保留判断结果供紧邻的 ELSE 使用。每一轮都重新求值。报告独立保存数据行、步骤、循环轮次和单步重复次数。定时任务将模型纳入确认快照，模型变更后停止后续调度。

## 三、本机项目与协作副本

1. 桌面工作台启动时只读取本机项目和设置。模块、文档、模型和测试数据归项目所有，原有未分模块的资源保留在默认模块。快捷请求保存后保留独立类型，可以转为正式接口。
2. 手动推送时，共享层从已保存项目生成脱敏快照。云端 ID 与本机数据库键、版本号分别维护。配对会话保留在内存，帐号权限在服务端逐个项目核对。
3. 网站和桌面各自提交所基于的云端版本。旧版本写入返回冲突。应用云端更新前桌面端检查本地修改、私密数据、活动任务和未保存的草稿，具体条件见[同步说明](../03-config/02-cloud.md)。
4. 桌面 HTTP 调试使用本机网络设置，实时调试使用独立直连。网页通过同源服务转发请求，项目权限与公网来源均需符合要求。自动化复用同一个场景执行器，发送请求的实现由各端分别提供。
