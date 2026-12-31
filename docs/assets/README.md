# 界面截图索引

> **维护提示** — 示例数据、主题、布局或入口改变时核对下表和引用页面。
> **最后验证** — 2027-01-01

## 一、来源与复核

下表截图状态均为 `CURRENT`，由[工作台](../../src/tests.rs)、[项目](../../src/projects.rs)、[本地 Mock](../../src/mock/tests.rs)、[目录](../../src/library/tests/catalog.rs)、[资源](../../src/resources/tests.rs)、[路径](../../src/request/path.rs)、[补全](../../src/completion/tests.rs)、[字段设计](../../src/schema/tests.rs)、[接口设计](../../src/request/details/design/tests.rs)、[订单示例](../../src/demo/contracts.rs)、[自动化](../../src/automation/tests.rs)、[流程图](../../src/automation/graph/tests.rs)、[拖动](../../src/automation/drag/tests.rs)、[趋势](../../src/automation/report/trend/tests.rs)、[套件与定时](../../src/scheduler/tests.rs)、[实时连接](../../src/realtime/tests.rs)、[协议](../../src/protocol/tests.rs)、[同步](../../src/cloud/tests.rs)和[版本对比](../../src/cloud/diff/tests.rs)的离屏测试使用合成项目和本机回环服务生成。数据、耗时和模型用量仅供演示。截图使用 CPUI 绘制，不包括系统窗口外框。更新方式见[开发验证](../05-maintenance/01-validation.md)。

| 场景 | 正式插图 |
| --- | --- |
| 项目 | [主窗口](./screenshots/project-home.png) · [新建资源](./screenshots/catalog-create.png) · [接入指南](./screenshots/shop-guide.png) · [云端连接](./screenshots/cloud-connect.png) |
| 接口编辑 | [路径参数](./screenshots/path-params.png) · [字段补全](./screenshots/completion-fields.png) · [变量补全](./screenshots/completion-vars-dark.png) · [字段设计](./screenshots/schema-fields.png) |
| 接口结构 | [订单设计与实时文档](./screenshots/order-design.png) · [完整文档](./screenshots/order-doc.png) |
| 本地 Mock | [路由选择](./screenshots/mock-setup.png) · [服务运行](./screenshots/mock-running.png) · [访问记录](./screenshots/mock-activity.png) · [深色小窗口](./screenshots/mock-compact-dark.png) |
| 分支与循环 | [订单流程图](./screenshots/branch-flow.png) · [小窗深色流程图](./screenshots/automation-graph-dark.png) · [设置区段](./screenshots/automation-loop.png) · [分支报告](./screenshots/branch-report.png) |
| 编排与复查 | [拖动步骤](./screenshots/automation-drag.png) · [条件组](./screenshots/automation-groups.png) · [并发选择](./screenshots/suite-parallel.png) · [套件报告](./screenshots/suite-parallel-report.png) · [场景趋势](./screenshots/report-trend.png) |
| 自动化 | [场景与数据](./screenshots/automation-home.png) · [深色数据表](./screenshots/automation-table-dark.png) |
| 步骤 | [执行规则](./screenshots/automation-flow.png) · [可用变量](./screenshots/automation-condition-keys.png) · [单价复查](./screenshots/demo-recheck.png) |
| 测试套件 | [商店回归](./screenshots/demo-suite.png) · [定时确认](./screenshots/timer-confirm.png) |
| 协议调试 | [本机回显](./screenshots/realtime-echo.png) · [GraphQL](./screenshots/protocol-graphql.png) · [MCP](./screenshots/protocol-mcp-dark.png) |
| 项目操作 | [标签菜单](./screenshots/catalog-tab-context.png) · [版本对比](./screenshots/cloud-diff.png) |
| 工作台 | [浅色](./screenshots/workbench.png) · [深色](./screenshots/dark.png) · [搜索](./screenshots/global-search.png) · [多选](./screenshots/tree.png) |
| 设置 | [导航](./screenshots/settings.png) · [外观](./screenshots/appearance.png) · [代理](./screenshots/network.png) |
| 请求 | [cURL](./screenshots/curl.png) · [草稿](./screenshots/code.png) · [已发送](./screenshots/code-light.png) · [深色代码](./screenshots/code-dark.png) |
| 阅读与测试 | [JSON 字段](./screenshots/reader.png) · [响应变化](./screenshots/compare.png) · [场景报告](./screenshots/report.png) |
| 模型 | [分屏](./screenshots/model.png) · [深色分屏](./screenshots/model-dark.png) · [耗时](./screenshots/time.png) · [回放](./screenshots/replay.png) · [模型对比](./screenshots/duel.png) |
| 结构化内容 | [Agent](./screenshots/agent.png) · [决策](./screenshots/systemone.png) · [图片](./screenshots/images.png) · [事件](./screenshots/events-expanded.png) |

## 二、运行时资源

应用图标和客户端标志纳入可执行文件，分别见[应用图标](../04-modules/03-icon.md)和[语言标志来源](../../assets/clients/README.md)。文档截图不参与构建。
