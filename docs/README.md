# ApiKit 文档中心

> **维护提示** — 调整工作台入口、开发流程、公开接口或文档分区时更新索引。
> **最后验证** — 2026-12-31

ApiKit 在本机保存项目，由 Rust 核心执行 HTTP 请求和自动化场景。桌面工作台和外部客户端共用核心逻辑。下面按使用场景列出当前实现和验证方法。

## 一、按任务阅读

| 任务 | 推荐入口 |
| --- | --- |
| 运行本机示例，调试接口，整理目录 | [工作台使用指南](./02-getting-started/01-workbench.md) |
| 查找 JSON 字段，回放事件，比较模型输出 | [响应调试](./04-modules/02-responses.md) |
| 确认哪些信息会保留在本机，定位代理和凭据选项 | [本机数据与设置](./03-config/01-local-data.md) |
| 部署独立服务，配置 SSO、项目权限、手动同步与线上调试 | [云端协作](./03-config/02-cloud.md) |
| 从外部工具操作项目 | [对外接口导航](./01-overview/02-public-api-catalog.md) · [MCP 与 Skill](./04-modules/04-mcp.md) |
| 了解源码分工与界面资源 | [项目架构](./01-overview/01-architecture.md) · [CPUI](./04-modules/01-cpui.md) · [应用图标](./04-modules/03-icon.md) |
| 检查改动和平台差异 | [开发验证](./05-maintenance/01-validation.md) · [Windows 构建](./06-build/01-windows.md) |
| 更新说明或提交代码 | [文档与提交规范](./00-doc-rules.md) · [界面截图索引](./assets/README.md) |

## 二、维护边界

产品说明从[仓库首页](../README.md)进入。实现行为以源码、测试和配置为准。协议字段及限制由模块页维护，页面示例只使用合成数据。提交前按[开发验证](./05-maintenance/01-validation.md)核对受影响页面和命令。
