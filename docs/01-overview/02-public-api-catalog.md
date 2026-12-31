# ApiKit 对外接口导航

> **对应代码**
> - `src/main.rs` — 命令行入口及桌面与 stdio 模式选择
> - `crates/apikit-core/src/mcp.rs` — 消息协议和连接生命周期
> - `crates/apikit-core/src/mcp/tools.rs` — 工具发现、权限与调用参数
> - `skills/apikit/SKILL.md` — 客户端可加载的操作说明
>
> **维护提示** — 调整命令行参数、MCP 工具、权限、结果或 Skill 时同步更新对应入口和验证步骤
> **最后验证** — 2026-12-31

## 一、按用途选择入口

启动桌面端、连接工具和加载客户端操作说明分别使用以下入口。只有 MCP 进程能通过标准输入输出接收外部工具调用。

| 标识 | 用途 | 入口与约定 |
| --- | --- | --- |
| `cli` | 启动工作台、查询版本或选择服务模式 | [命令行实现](../../src/main.rs)，参数见下节 |
| `mcp` | 查询已保存的项目与测试报告，按权限保存定义或运行测试 | [MCP](../04-modules/04-mcp.md)，由客户端启动本机进程 |
| `skill` | 指导外部客户端选择工具、核对目标与处理结果 | [Skill](../../skills/apikit/SKILL.md)，配合已经连接的 MCP 使用 |

## 二、命令行

程序按第一个参数选择模式。Windows 可执行文件名为 `apikit.exe`。

| 调用 | 行为 |
| --- | --- |
| `apikit` | 打开本机桌面工作台 |
| `apikit` 加 `--mcp` | 通过 stdio 处理 JSON-RPC 消息，不打开桌面窗口或监听网络端口 |
| `apikit` 加 `--version` | 打印程序名称和包版本后退出 |
| `apikit` 加 `--help` 或 `-h` | 打印用法后退出 |

## 三、集成与验证

先核对本机数据目录和权限，再用只读调用验证连接。桌面未保存的修改和会话私密值不在外部进程的可见范围内。

1. 使用 `apikit --version` 和 `apikit --help` 核对正在使用的可执行文件。
2. 按 [MCP 接入说明](../04-modules/04-mcp.md) 启动 `apikit --mcp`，完成 `initialize` 后调用 `tools/list`。默认可以看到六个只读工具。
3. 调用 `list_projects` 核对项目 ID 和版本。写入和联网分别授权，Skill 不会改变服务端权限。
4. 接口有变化时，核对工具参数、返回字段、取消语义和版本冲突处理，运行 `cargo test --locked -p apikit-core --lib mcp::`，再用客户端验证首次连接与工具发现。
