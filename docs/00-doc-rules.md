# 文档编写规范

> **维护提示** — 文档分区、标题、变更触发表、提交格式或自动检查变化时更新。
> **最后验证** — 2026-12-31

## 一、适用范围与事实源

本规范适用于仓库首页、[文档中心](./README.md)、正式编号页和资源索引。当前源码、测试和配置决定已实现的行为。说明中写清平台、前提和限制。实测、离屏渲染与计划分别表述。技能文件和第三方许可保留其专用格式。

## 二、文件与目录命名

1. 正式目录从 `01-overview` 开始连续编号。目录和文件采用两位数字、连字符与小写英文主题，例如 `04-modules/02-responses.md`。
2. 首页和文档中心用 `README.md`。普通模块索引使用 `00-overview.md`。存量页面尽量不改号。
3. 当前维护概览、上手、配置、模块、维护、构建六区。截图和静态资源归 `docs/assets/`，由索引记录来源、状态和复核时间。临时输出放在被忽略的目录。禁止在 `docs/superpowers/` 另建文档树。

## 三、标题层级

每篇只有一个无编号 H1。H2 用「一、概述」，H3 用「1、职责」，H4 用「（1）入口」，H5 用「①、步骤」。同一父标题内从一开始连续编号，不跳级，最多五级。更细内容改用列表。

## 四、文档头部

行为和架构页在 H1 后列出仓库相对路径。索引和规范可省略代码清单。每次核对当前实现后才更新日期。

```markdown
> **对应代码**
> - `src/main.rs` — 桌面入口和事件分发
>
> **维护提示** — 启动参数或事件处理变化时更新。
> **最后验证** — YYYY-MM-DD
```

## 五、内容组织与样式

使用中文描述操作和可观察结果，控件名用中文引号。步骤使用有序列表，精确对应关系用表格。路径、参数和字段用行内代码，代码块标注语言。资料有多个状态时标明 `CURRENT`、`DRAFT`、`SUPERSEDED` 或 `ARCHIVED`。仅发布已脱敏的示例和截图。

## 六、链接与引用

本仓引用使用相对路径，优先指向具体页面。移动文件需同时检查入口、反向链接、资源和校验清单。外部协议链接指向原始资料。禁止提交依赖个人目录的链接、凭据及私有服务信息。

## 七、代码与文档同步

按改动选择下表中的维护入口。涉及多项时逐一核对，公共协议变动还需同步消费者和回归用例。

| 变化范围 | 需要核对的页面或清单 |
| --- | --- |
| 入口、架构和依赖 | [首页](../README.md)、[架构](./01-overview/01-architecture.md)、[CPUI](./04-modules/01-cpui.md) |
| 请求、目录、快捷键、自动化 | [工作台](./02-getting-started/01-workbench.md)、[截图索引](./assets/README.md) |
| 响应、解析、流式事件、资源控制 | [响应调试](./04-modules/02-responses.md) |
| 存储、变量、会话、代理与证书 | [本机数据](./03-config/01-local-data.md) |
| 网页工作台、HTTP 路由、单点登录与项目同步 | [云端协作](./03-config/02-cloud.md)、[接口导航](./01-overview/02-public-api-catalog.md)、[清单](../scripts/public-api-docs-manifest.json) |
| 命令行、工具参数、鉴权、返回或错误 | [接口导航](./01-overview/02-public-api-catalog.md)、[MCP](./04-modules/04-mcp.md)、[清单](../scripts/public-api-docs-manifest.json)、[技能](../skills/apikit/SKILL.md) |
| 构建、平台、CI | [验证](./05-maintenance/01-validation.md)、[Windows](./06-build/01-windows.md) |

## 八、版本控制与校验

### 1、提交说明

使用中文填写标题摘要和正文，标题不以句号结束。没有关联编号时填「无」。下列字段顺序为提交工具的输入格式。

```text
type(scope): 一句话说明模块和结果

原因：
<问题、目标和验收价值>
事项：
<同一事项的稳定名称>
关联：
<Issue、需求编号或无>

改动：
- <范围>：<可复查的改动>

验证：
<命令、结果及未覆盖的范围>

Co-Authored-By: <实际协作者>
```

允许类型为 `feat`、`fix`、`hotfix`、`refactor`、`arch`、`perf`、`security`、`docs`、`ops`、`infra`、`chore`、`research`、`ai` 和 `revert`。`test`、`build` 仅作同一事项的附属提交。文档标题用 `docs(scope)`。避免单独使用「更新」「优化」或 `wip` 等无法判断结果的摘要。按实际参与者填写署名，多人分行，纯人工提交可省略。

### 2、提交粒度

每笔提交聚焦一个可独立复核的修改点。同一事项的多笔提交及后续修复沿用相同事项名称。实现与对应单测同交，宿主接线和场景回归一起提交。正式文档可以紧随功能单独提交。约超过 1,000 有效行时按职责再拆，无法拆分的部分说明原因。禁止提交构建产物、测试结果、渲染缓存、工作区数据库和原始日志。

### 3、提交前检查

在本仓执行 `npm run git:hooks:install`，仅为当前仓库启用 `.githooks/commit-msg`。可用 `npm run --silent commit:check -- --sample` 查看样例。运行 `npm run docs:check`、`npm run docs:check:strict` 和 `node scripts/check-public-api-docs.mjs --base <改动前提交>`。执行[受影响的回归测试](./05-maintenance/01-validation.md)，用 `git diff --cached --check` 和 `git diff --cached --stat` 复查暂存范围。自动检查通过后，仍需人工核对事项归属、行为描述和验证范围。
