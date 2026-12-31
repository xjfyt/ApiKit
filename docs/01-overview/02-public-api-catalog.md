# ApiKit 对外接口导航

> **对应代码**
> - `src/main.rs` — 命令行入口及桌面与 stdio 模式选择
> - `crates/apikit-core/src/mcp.rs` — 消息协议和连接生命周期
> - `crates/apikit-core/src/mcp/tools.rs` — 工具发现、权限与调用参数
> - `skills/apikit/SKILL.md` — 客户端可加载的操作说明
> - `crates/apikit-server/src/lib.rs` — 协作服务和网页入口
> - `crates/apikit-server/src/auth.rs` — 会话和桌面配对
> - `crates/apikit-server/src/users.rs` — 账号与站点权限
> - `crates/apikit-server/src/oidc.rs` — 浏览器单点登录
> - `crates/apikit-server/src/projects.rs` — 云端项目、成员、版本和调试路由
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
| `server` | 管理云端账号、项目版本和成员权限，运行线上测试 | [服务配置与部署](../03-config/02-cloud.md)，网页和桌面共用 HTTP 接口 |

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
3. 调用 `list_projects` 核对项目 ID 和版本。用 `list_requests` 返回的 `module_id` 和 `quick` 区分同名接口与快捷请求。空模块 ID 表示默认模块。工具新增请求落在默认模块，修改已有请求保留其模块。`list_scenarios` 的 `rows` 计入引用的静态测试数据。写入和联网分别授权。
4. 接口有变化时，核对工具参数、返回字段、取消语义和版本冲突处理，运行 `cargo test --locked -p apikit-core --lib mcp::`，再用客户端验证首次连接与工具发现。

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
| `GET /api/users` | 站点管理员或项目所有者查询用户目录 `users`，每项另有 `sso` 标志 |
| `POST /api/users` | 站点管理员提交 `username`、`password` 和可选 `admin`，返回新账号 `user` |
| `PUT /api/users/{user_id}` | 站点管理员设置 `disabled`、`admin` 或重设本地账号 `password`，返回 `user`。不能停用自己或移除自己的管理员权限 |

### 2、项目与版本

路径中的 `{id}` 使用云端分配的项目 ID，`version` 从 1 递增，均与桌面工程内的 `project.id` 和 `project.revision` 分开。项目详情包含 `id`、`name`、`version`、`role` 和 `project` 快照。站点管理员同样需要获得项目角色。所有者 `owner` 管理成员，编辑者 `editor` 和所有者可以写入与执行，查看者 `viewer` 只读。

| 方法与路径 | 条件和结果 |
| --- | --- |
| `GET /api/projects` | 返回已加入项目的 `projects` 摘要列表，省略快照 |
| `POST /api/projects` | 提交 `project` 创建项目并成为所有者，返回项目详情 |
| `GET /api/projects/{id}` | 读取当前项目详情 |
| `PUT /api/projects/{id}` | 提交最近读到的 `version` 和修改后的 `project`，成功返回新版本详情。遇到冲突先拉取并核对差异 |
| `GET /api/projects/{id}/versions` | 返回最近 100 个版本的 `versions` 列表，含 `version`、`username` 和以 Unix 秒计的 `created_at` |
| `GET /api/projects/{id}/versions/{version}` | 读取指定版本详情。恢复时以当前版本号和历史快照写入新版本 |
| `GET /api/projects/{id}/members` | 项目成员查询 `members`，含 `id`、`username`、`role`、`disabled` |
| `PUT /api/projects/{id}/members/{user_id}` | 所有者将指定用户的 `role` 设为 `editor` 或 `viewer` |
| `DELETE /api/projects/{id}/members/{user_id}` | 所有者移除指定成员，所有者自身角色固定 |

### 3、调试与转换

以下三个入口限编辑者和所有者调用。生成代码和执行请求时可以附带 `version`，服务端在项目已更新时返回 `409`。这些操作不会改写项目快照。

| 方法与路径 | 输入和结果 |
| --- | --- |
| `POST /api/projects/{id}/import-curl` | 提交最多 64 KiB 的命令文本 `text`，返回解析后的 `request` 和 `warnings` |
| `POST /api/projects/{id}/codegen` | 提交 `request` 和从 0 开始的[客户端索引](../../crates/apikit-core/src/codegen.rs) `index`，返回 `code` 和 `warnings` |
| `POST /api/projects/{id}/execute` | 提交单个 `request` 获取响应，或提交已保存的 `scenario_id` 获取运行报告。测试数据按行展开，最多执行 100 步 |

服务端仅允许访问 `APIKIT_ONLINE_ORIGINS` 列出的公网来源，留空时关闭在线执行。涉及本机接口、私密变量或本地附件的操作请在桌面完成。调试请求成功送达服务端后，还要核对目标响应的 `status`、`error` 或场景报告的 `passed` 及各步结果。

## 五、协议变更验证

变更入口时同步[接口清单](../../scripts/public-api-docs-manifest.json)。运行 `npm run docs:check:strict` 和 `node scripts/check-public-api-docs.mjs --base <改动前提交>`。脚本检查 `/api/` 和 `/auth/` 下显式登记的方法与路径。参数解析、权限和版本冲突另用 `cargo test --locked -p apikit-server` 验证。
