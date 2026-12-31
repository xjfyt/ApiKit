# ApiKit 对外接口导航

> **对应代码**
> - `src/main.rs` — 命令行入口及桌面与 stdio 模式选择
> - `crates/apikit-core/src/mcp.rs` — 消息协议和连接生命周期
> - `crates/apikit-core/src/mcp/tools.rs` — 工具发现、权限与调用参数
> - `crates/apikit-core/src/runner/plan.rs` — 场景步骤条件和执行计划
> - `skills/apikit/SKILL.md` — 客户端可加载的操作说明
> - `crates/apikit-server/src/lib.rs` — 协作服务和网页入口
> - `crates/apikit-server/src/auth.rs` — 会话和桌面配对
> - `crates/apikit-server/src/users.rs` — 账号与站点权限
> - `crates/apikit-server/src/oidc.rs` — 浏览器单点登录
> - `crates/apikit-server/src/projects.rs` — 云端项目、成员、版本和调试路由
> - `crates/apikit-server/src/projects/delta.rs`、`crates/apikit-core/src/cloud/delta.rs` — 增量拉取与快照还原
> - `crates/apikit-server/src/audit.rs` — 审计记录与分页
> - `crates/apikit-server/src/projects/tools.rs`、`crates/apikit-server/src/execute.rs` — 在线调试与场景执行
>
> **维护提示** — 调整命令行、MCP、Skill 或 HTTP 路由、权限和返回值时同步更新入口和验证步骤。
> **最后验证** — 2026-12-31

## 一、按用途选择入口

日常开发可单独启动桌面端。外部工具通过本机进程读写已保存的项目。团队协作时单独启动服务端，桌面端按需连接。

| 标识 | 用途 | 入口与约定 |
| --- | --- | --- |
| `cli` | 启动工作台、查询版本或选择服务模式 | [命令行实现](../../src/main.rs)，参数见下节 |
| `mcp` | 查询已保存的项目与测试报告，按权限保存定义或运行测试 | [MCP](../04-modules/04-mcp.md)，由客户端启动本机进程 |
| `skill` | 指导外部客户端选择工具、核对目标与处理结果 | [Skill](../../skills/apikit/SKILL.md)，配合已经连接的 MCP 使用 |
| `server` | 管理账号、成员和版本，增量拉取项目，运行线上测试并查询审计记录 | [服务配置与部署](../03-config/02-cloud.md)，网页和桌面共用 HTTP 接口 |

## 二、命令行

程序按第一个参数选择模式。Windows 可执行文件名为 `apikit.exe`。

| 调用 | 行为 |
| --- | --- |
| `apikit` | 打开本机桌面工作台 |
| `apikit` 加 `--mcp` | 通过 stdio 处理 JSON-RPC 消息，不打开桌面窗口或监听网络端口 |
| `apikit` 加 `--version` | 打印程序名称和包版本后退出 |
| `apikit` 加 `--help` 或 `-h` | 打印用法后退出 |

## 三、本机工具接入

先核对本机数据目录和权限，再用只读调用验证连接。桌面未保存的修改和会话私密值不在外部进程的可见范围内。

1. 使用 `apikit --version` 和 `apikit --help` 核对正在使用的可执行文件。
2. 按 [MCP 接入说明](../04-modules/04-mcp.md) 启动 `apikit --mcp`，完成 `initialize` 后调用 `tools/list`。默认可以看到六个只读工具。
3. 调用 `list_projects` 核对项目 ID 和版本。用 `list_requests` 返回的 `module_id` 和 `quick` 区分同名接口与快捷请求。空模块 ID 表示默认模块。工具新增请求落在默认模块，修改已有请求保留其模块。写入和联网分别授权。
4. `list_projects` 返回套件数量 `suites`。`list_scenarios` 列出套件的有序场景 ID 和每个场景的执行规则摘要。运行场景前核对 `rows`、`planned_steps` 和 `planned_wait_ms`。总等待含每次执行前的步骤等待和请求等待。MCP 单次场景最多 100 个步骤位置（含所有数据行）和 100 次请求，计划等待须少于 120 秒。
5. 用 `list_reports`、`get_report` 返回的 `scene_id`、`suite_id` 和 `run_id` 定位场景及同一次套件运行。`get_report` 的 `suite_duration_us` 为整轮耗时（微秒），`suite_parallelism` 为并发上限。两项可为 `null`。同一轮只统计一次套件耗时。MCP 报告的行、步骤和重复序号 `iteration` 从 1 开始。
6. 接口有变化时，核对工具参数、返回字段、取消语义和版本冲突处理，运行 `cargo test --locked -p apikit-core --lib mcp::`，再用客户端验证首次连接与工具发现。

## 四、协作服务接口

以下路径相对于服务根地址。除浏览器跳转外，以 JSON 交互。调用方先检查 HTTP 状态码，服务端业务错误在 `error` 字段提供说明。未登录或会话失效返回 `401`，越权操作可返回 `403`，项目不存在或当前用户未加入时返回 `404`，版本冲突返回 `409`。

### 1、身份和会话

网页端使用同源请求和 HttpOnly Cookie。登录后的写操作还需将 `csrf` 值放入 `x-csrf-token` 请求头。桌面端以 `x-apikit-client: desktop` 标识配对或登录请求，后续使用 `Authorization: Bearer <token>`，全程省略 `Origin` 和 `Cookie`。用户摘要包含 `id`、`username`、`admin` 和 `disabled`。

| 方法与路径 | 条件和结果 |
| --- | --- |
| `GET /api/status` | 读取是否需要初始化 `bootstrap` 及单点登录是否可用 `sso` |
| `POST /api/bootstrap` | 在本机回环地址用 `username` 和 `password` 创建首位管理员并登录，仅限用户表为空时 |
| `POST /api/login` | 提交 `username` 和 `password`，网页返回 `user` 和 `csrf`，桌面协议返回 `user` 和 `token` |
| `GET /auth/oidc/start` | 浏览器跳转至已配置的身份提供方 |
| `GET /auth/oidc/callback` | 处理 `code` 和 `state`，成功后建立网页会话并返回首页。首次登录创建普通账号，按发行方和主体标识关联 |
| `GET /api/me` | 返回 `user`、`csrf` 和允许线上测试的来源 `allowed_origins` |
| `POST /api/pair` | 网页会话生成一次性配对码 `code`，`expires_in` 为 300 秒，同一会话仅最新码有效 |
| `POST /api/pair/exchange` | 桌面提交 `code`，换取 `user` 和 `token` |
| `POST /api/logout` | 注销当前会话，成功返回 `ok` |
| `GET /api/users` | 站点管理员、项目所有者或维护者查询用户目录 `users`，每项另有 `sso` 标志 |
| `POST /api/users` | 站点管理员提交 `username`、`password` 和可选 `admin`，返回新账号 `user` |
| `PUT /api/users/{user_id}` | 站点管理员设置 `disabled`、`admin` 或重设本地账号 `password`，返回 `user`。不能停用自己或移除自己的管理员权限 |

### 2、项目与版本

路径中的 `{id}` 使用云端分配的项目 ID，`version` 从 1 递增，均与桌面工程内的 `project.id` 和 `project.revision` 分开。项目详情包含 `id`、`name`、`version`、`role` 和 `project` 快照。站点管理员同样需要获得项目角色。所有者 `owner`、维护者 `maintainer` 和编辑者 `editor` 可以写入与执行。执行者 `runner` 可以执行已保存的请求和场景，查看者 `viewer` 只读。

| 方法与路径 | 条件和结果 |
| --- | --- |
| `GET /api/projects` | 返回已加入项目的 `projects` 摘要列表，省略快照 |
| `POST /api/projects` | 提交 `project` 创建项目并成为所有者，返回项目详情 |
| `GET /api/projects/{id}` | 读取当前项目详情 |
| `GET /api/projects/{id}/delta` | 携带基准版本查询参数 `base`，返回增量或完整项目详情 |
| `PUT /api/projects/{id}` | 提交最近读到的 `version` 和修改后的 `project`，成功返回新版本详情。遇到冲突先拉取并核对差异 |
| `GET /api/projects/{id}/versions` | 返回最近 100 个版本的 `versions` 列表，含 `version`、`username` 和以 Unix 秒计的 `created_at` |
| `GET /api/projects/{id}/versions/{version}` | 读取指定版本详情。恢复时以当前版本号和历史快照写入新版本 |
| `GET /api/projects/{id}/members` | 项目成员查询 `members`，含 `id`、`username`、`role`、`disabled` |
| `PUT /api/projects/{id}/members/{user_id}` | 所有者和维护者可分配 `editor`、`runner` 或 `viewer`。只有所有者可授予或变更 `maintainer` |
| `DELETE /api/projects/{id}/members/{user_id}` | 所有者可移除其他成员，维护者仅可移除编辑者、执行者和查看者。所有者角色固定 |

以 `?base=7` 拉取版本 7 之后的变化。若返回 `project`，按完整快照处理。增量响应包含 `id`、`name`、`version`、`role`、`base` 和 `delta`。只对相同项目、相同基准版本的共享快照应用增量。请用[快照还原实现](../../crates/apikit-core/src/cloud/delta.rs)校验基准与结果，校验失败时重新读取项目详情。

`delta.schema` 当前为 1。`delta.source` 和 `delta.result` 记录增量应用前后的共享快照摘要，对 `serde_json::to_vec(&project)` 的字节计算 SHA-256，采用小写十六进制。未包含的资源沿用基准快照。

| 字段 | 增量中的表示 |
| --- | --- |
| `name`、`description`、`folders` | 各自的新值，整体替换该字段 |
| `requests`、`modules`、`documents`、`datasets`、`scenarios`、`suites` | `set` 数组包含新增或修改后的完整资源。若有 `order`，只保留所列 ID 并按其顺序重排 |
| `models`、`model_modules` | `set` 对象存放新增或修改的键值，`remove` 数组列出删除的键 |

场景的 `options` 与 `steps` 按位置对应。单条条件使用 `variable`、`op`、`expected`。组合条件设置 `op` 为 `groups`，顶层 `variable` 和 `expected` 留空。`groups` 包含 1 至 8 组，每组 1 至 8 条条件，组内全部满足、组间任一满足即可。其他模式省略 `groups`。

例如，商品编号为 `A17` 且状态为 `ready`，或者尚无 `status` 变量时执行该步骤。对应的单步设置如下。

```json
{
  "op": "groups",
  "variable": "",
  "expected": "",
  "groups": [
    [
      { "variable": "sku", "op": "eq", "expected": "A17" },
      { "variable": "status", "op": "eq", "expected": "ready" }
    ],
    [{ "variable": "status", "op": "missing", "expected": "" }]
  ]
}
```

可用运算符为 `eq`、`ne`、`contains`、`exists`、`missing`。变量缺失时仅 `missing` 成立。变量的值含脱敏占位符时，五种判断均不成立。每行进入步骤时判断一次，多个组同时满足也只按 `repeat` 指定的次数执行。

### 3、审计记录

| 方法与路径 | 读取条件与范围 |
| --- | --- |
| `GET /api/admin/audit` | 站点管理员查询账号、会话与配对事件 |
| `GET /api/projects/{id}/audit` | 项目所有者查询版本、成员和在线执行事件 |

首次读取不传参数，按事件 ID 倒序返回最多 50 条 `events`。有更多记录时，把 `next` 值作为下一次请求的 `before` 查询参数，只取该 ID 之前的事件。`next` 为 `null` 时已到末页。游标仅适用于原站点或项目的对应列表。

每条记录包含 `id`、Unix 秒时间 `created`、操作人用户名 `actor`、操作类型 `action`，以及可能为 `null` 的目标用户名 `target`、项目版本 `version` 和角色 `role`。执行记录表示已获授权的调用尝试，不能据此判断目标是否响应或断言是否通过。

### 4、调试与转换

以下入口均要求执行权限，其中导入 cURL 还需要项目写权限。生成代码和执行请求时，服务端会检查已提供的 `version`，版本过期返回 `409`。这些操作不会改写项目快照。

| 方法与路径 | 输入和结果 |
| --- | --- |
| `POST /api/projects/{id}/import-curl` | 提交最多 64 KiB 的命令文本 `text`，返回解析后的 `request` 和 `warnings` |
| `POST /api/projects/{id}/codegen` | 提交 `request` 和从 0 开始的[客户端索引](../../crates/apikit-core/src/codegen.rs) `index`，返回 `code` 和 `warnings` |
| `POST /api/projects/{id}/execute` | 使用下表中的一种方式提交，返回请求响应或场景报告。执行者不能追加覆盖字段 |

| 执行内容 | 提交字段 | 权限与版本 |
| --- | --- | --- |
| 已保存请求 | `request_id`、`version` | 有执行权限即可，必须提供版本 |
| 已保存场景 | `scenario_id`、`version` | 执行者必须提供版本，有写权限者可省略版本 |
| 临时调试 | `request`、`version` | 需要写权限，版本可省略 |

例如执行版本 7 的既有请求，提交 `{"version":7,"request_id":"item-detail"}`，把 `item-detail` 换成当前项目的请求 ID。网页运行套件时，浏览器按场景分别调用 `execute`，沿用同一项目版本。默认串行，可在网页为本次运行选择并发 2 至 4 个场景。并发上限由浏览器控制，无需向 `execute` 增加字段。

HTTP 场景报告中的 `row`、`step` 和 `iteration` 从 0 开始。场景的 `duration_us` 为含等待的总微秒数。响应与报告中各步骤的 `elapsed_us` 为请求微秒数，兼容字段 `elapsed_ms` 仍向下取整。未执行或没有相应计时时，微秒字段可以缺失。计划请求数计入执行次数和所有数据行，条件步骤按可能执行计算。线上场景的步数和等待上限见[网页执行范围](../03-config/02-cloud.md)。

服务端仅允许访问 `APIKIT_ONLINE_ORIGINS` 列出的公网来源，留空时关闭在线执行。涉及本机接口、私密变量或本地附件的操作请在桌面完成。调试请求成功送达服务端后，还要核对目标响应的 `status`、`error` 或场景报告的 `passed` 及各步结果。

## 五、协议变更验证

变更入口时同步[接口清单](../../scripts/public-api-docs-manifest.json)。运行 `npm run docs:check:strict` 和 `node scripts/check-public-api-docs.mjs --base <改动前提交>`。脚本检查 `/api/` 和 `/auth/` 下显式登记的方法与路径。参数解析、权限和版本冲突另用 `cargo test --locked -p apikit-server` 验证。
