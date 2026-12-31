# 通过 MCP 操作本机 ApiKit

ApiKit 的桌面应用不调用模型。需要自动化时，外部客户端可以启动同一可执行文件的 `--mcp` 模式。每个进程只与启动它的客户端通过标准输入和标准输出交换 JSON，不开放 MCP 网络端口。客户端自身如何处理数据由其配置决定，请只连接可信客户端。

## 首次连接

构建本地二进制后，在支持 MCP 的客户端配置一个 stdio 服务。将下列 `command` 换成本机可执行文件的绝对路径。Windows 使用 `apikit.exe`，JSON 路径中的反斜杠需要转义。

```json
{
  "mcpServers": {
    "apikit": {
      "command": "/path/to/ApiKit/target/debug/apikit",
      "args": ["--mcp"]
    }
  }
}
```

默认提供六个只读工具。先在客户端调用 `list_projects` 查找项目 ID 和版本。如果没有项目，在桌面端保存一个项目，或者在允许写入的独立测试目录中创建项目。

要使用配套技能，把仓库的 [skills/apikit](../skills/apikit/SKILL.md) 目录复制到客户端的技能目录。例如 Codex 可以使用 `$CODEX_HOME/skills/apikit`，未配置时使用 `~/.codex/skills/apikit`。技能与 MCP 连接分别配置。示例指令为「使用 $apikit 查看本地项目，汇总报价校验最近一次运行的失败步骤，不要重跑」。

## 控制权限

在上述 `apikit` 对象中按需要添加 `env` 字段，保存后重启连接。权限由启动环境决定，工具参数无法打开其他能力。

| 环境变量 | 默认值与影响 |
| --- | --- |
| `APIKIT_HOME` | 默认使用与桌面端相同的应用数据目录。独立测试时选一个空目录。 |
| `APIKIT_MCP_PROJECT` | 默认可见全部本地项目。指定项目 ID 后，只能访问该项目，并隐藏新建项目工具。 |
| `APIKIT_MCP_WRITE` | 默认关闭。设为 `1` 才能保存、新建或编辑。 |
| `APIKIT_MCP_ORIGINS` | 默认禁止网络请求。填入逗号分隔的完整 HTTP(S) 来源，例如 `http://127.0.0.1:8080,https://api.example.com`。匹配协议、主机及端口。禁止通配符、路径、认证信息和自动跳转。 |

例如，要在独立目录测试新建和发送，可以给客户端指定以下环境。将目录和端口替换成自己的测试目录及已启动的测试服务端口。

```json
{
  "APIKIT_HOME": "/path/to/empty-test-directory",
  "APIKIT_MCP_WRITE": "1",
  "APIKIT_MCP_ORIGINS": "http://127.0.0.1:8080"
}
```

写入许可和网络许可彼此独立。只给写入权限可以创建请求或场景，不会自动发送。只给来源许可仍能运行命中的已保存请求，包括有远程副作用的方法。来源许可按站点生效，不能限制单一路径。建议在外部客户端保留运行确认，优先绑定测试项目及测试来源。内置示例商店使用启动时分配的回环端口，只在桌面应用运行时使用当前端口。

## 可用工具

| 工具 | 参数与行为 |
| --- | --- |
| `list_projects` | 列出项目 ID、名称、当前已保存环境、数量与 `revision`。 |
| `list_requests` / `list_scenarios` | 用 `project_id` 查看接口和来源、场景步骤的请求 ID、数据行数。 |
| `list_reports` / `get_report` | 列出该项目本地已保存的报告。用 `project_id`、`report_id` 查阅前 500 个步骤的状态、耗时和失败断言序号。行号与序号从 1 开始。 |
| `preview_curl` | 用 `curl` 静态解析一条命令。只返回摘要和警告，绝不调用 shell、读附件、保存或发送。 |
| `create_project` | 仅在允许写入、未限定单个项目时可用。用 `name` 新建空项目。 |
| `import_curl` | 提供 `name`、`curl` 和可选 `folder`，新增未发送的请求。有警告的导入需在桌面端核对。 |
| `save_request` | 提供 `name`、`url` 新建。提供 `request_id` 局部修改。可传 `method`、`folder`、`headers`、`body_kind`、`body`、`expected_status`。请求头对象整体替换。状态码参数设置单条状态码断言。 |
| `create_scenario` | 用 `name` 和有序请求 ID 数组 `steps` 保存场景，不会运行。 |
| `run_request` / `run_scenario` | 传 `request_id` 或 `scenario_id` 运行。仅返回本次结果，不写入历史或本地报告。 |

所有针对现有项目的写入和运行都要带上 `project_id` 与最新 `revision`。例如刚创建项目后，用最新版本新建一个测试请求。

```json
{
  "project_id": "<list_projects 返回的 id>",
  "revision": 1,
  "name": "检查测试服务",
  "method": "GET",
  "url": "http://127.0.0.1:8080/health",
  "expected_status": 200
}
```

从保存结果得到 `saved.id` 和新版本。若确实要发送，向 `run_request` 提交该项目 ID、新版本和请求 ID。版本不匹配时重新读取后核对编辑。桌面未保存修改不会同步到 MCP 进程。如果桌面仍显示旧版本，请在保留未保存内容后重新加载项目。

## 边界与排障

- 标准输出仅写逐行 JSON-RPC。进程支持 [MCP stdio](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports)、[初始化协商](https://modelcontextprotocol.io/specification/2025-11-25/basic/lifecycle)、[工具发现与调用](https://modelcontextprotocol.io/specification/2025-11-25/server/tools) 和 [取消通知](https://modelcontextprotocol.io/specification/2025-11-25/basic/utilities/cancellation)。输入单行上限 1 MiB，同时最多 4 个工具调用。
- 外部客户端会收到项目名称、环境名称、接口名称、来源和结果摘要。不要在名称中写入隐私数据。原始路径、请求头值、正文、环境变量值、断言实际值和错误原文均不返回。客户端可能记录参数，请勿把真实凭据写入命令或工具参数。
- 禁止使用二进制文件和表单附件。允许绝对地址、`/path` 和 `{{baseUrl}}/path`，运行前固定来源，路径和查询参数仍可使用变量。MCP 禁用自动跳转。每次场景最多 100 个步骤，按数据行合计。单个请求上限 60 秒，整次运行上限 120 秒。停止或超时无法撤销服务端已处理的操作。
- 若客户端缺少某项工具，先检查启动进程的环境变量和 `tools/list`。使用 `cargo test -p apikit-core --lib mcp::` 可运行隔离数据库和本机回环服务测试。
