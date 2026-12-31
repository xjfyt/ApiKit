# 通过 MCP 操作本机 ApiKit

> **对应代码**
> - `src/main.rs` — 命令行分发
> - `crates/apikit-core/src/mcp.rs` — stdio 传输、版本协商和取消
> - `crates/apikit-core/src/mcp/tools.rs` — 工具注册、参数、授权和结果摘要
> - `crates/apikit-core/src/mcp/tools/inspect.rs` — 结构摘要、离线校验和场景预检
> - `crates/apikit-core/src/mcp/tests.rs` — 协议和本机联调测试
> - `crates/apikit-core/src/mcp/tests/inspect.rs` — 只读工具权限、脱敏、场景开销及无网络调用验证
> - `crates/apikit-core/src/store/summary.rs` — 项目列表摘要
> - `crates/apikit-core/src/runner/plan.rs` — 分支、循环、重复次数和等待时间预检
> - `crates/apikit-core/src/contract.rs` — 响应结构校验
> - `src/scheduler/batch.rs` — 本机套件运行与报告计时
> - `skills/apikit/SKILL.md` — 外部客户端的操作说明
>
> **维护提示** — 协议版本、工具签名、权限、结果字段或运行限制变化时，同步核对对外接口导航和 Skill
> **最后验证** — 2027-01-01

ApiKit 的桌面应用不调用模型。需要自动化时，外部客户端可以启动同一可执行文件的 `--mcp` 模式。每个进程只与启动它的客户端通过标准输入和标准输出交换 JSON，不开放 MCP 网络端口。客户端自身如何处理数据由其配置决定，请只连接可信客户端。

## 一、首次连接

构建本地二进制后，在支持 MCP 的客户端配置一个 stdio 服务。示例假定客户端能在 `PATH` 中找到 `apikit`，否则将 `command` 换成本机可执行文件的完整路径。Windows 使用 `apikit.exe`，JSON 路径中的反斜杠需要转义。

```json
{
  "mcpServers": {
    "apikit": {
      "command": "apikit",
      "args": ["--mcp"]
    }
  }
}
```

默认提供九个只读工具。先在客户端调用 `list_projects` 查找项目 ID 和版本。如果没有项目，在桌面端保存一个项目，或者在允许写入的独立测试目录中创建项目。

要使用配套技能，把仓库的 [skills/apikit](../../skills/apikit/SKILL.md) 目录复制到客户端的技能目录。例如 Codex 可以使用 `$CODEX_HOME/skills/apikit`，未配置 `CODEX_HOME` 时使用当前用户目录下的 `.codex/skills/apikit`。技能与 MCP 连接分别配置。示例指令为「使用 $apikit 查看本地项目，汇总报价校验最近一次运行的失败步骤，不要重跑」。

## 二、控制权限

在上述 `apikit` 对象中按需要添加 `env` 字段，保存后重启连接。权限由启动环境决定，工具参数无法打开其他能力。

| 环境变量 | 默认值与影响 |
| --- | --- |
| `APIKIT_HOME` | 默认使用与桌面端相同的应用数据目录。独立测试时选一个空目录。 |
| `APIKIT_MCP_PROJECT` | 默认可见全部本地项目。指定项目 ID 后，只能访问该项目，并隐藏新建项目工具。 |
| `APIKIT_MCP_WRITE` | 默认关闭。设为 `1` 才能保存、新建或编辑。 |
| `APIKIT_MCP_ORIGINS` | 默认禁止网络请求。填入逗号分隔的完整 HTTP(S) 来源，例如 `http://127.0.0.1:8080,https://api.example.com`。匹配协议、主机及端口。禁止通配符、路径、认证信息和自动跳转。 |

例如，要在独立目录测试新建和发送，可以给客户端指定以下环境。将占位符换成一个独立空目录的完整路径，端口换成已启动的测试服务端口。

```json
{
  "APIKIT_HOME": "<独立测试目录>",
  "APIKIT_MCP_WRITE": "1",
  "APIKIT_MCP_ORIGINS": "http://127.0.0.1:8080"
}
```

写入许可和网络许可彼此独立。只给写入权限可以创建请求或场景，不会自动发送。只给来源许可仍能运行命中的已保存请求，包括有远程副作用的方法。来源许可按站点生效，不能限制单一路径。建议在外部客户端保留运行确认，优先绑定测试项目及测试来源。内置示例商店使用启动时分配的回环端口，只在桌面应用运行时使用当前端口。

## 三、可用工具

连接后先查看 `tools/list` 返回的工具及其参数。默认可见 9 个只读工具，允许写入和运行且未限定单个项目时共 15 个。限定项目后，`list_projects` 只读取该项目摘要。按项目 ID 调用工具时只载入对应项目，其他项目的损坏记录不会阻断本次读取。

| 工具 | 参数与行为 |
| --- | --- |
| `list_projects` | 列出项目 ID、名称、当前已保存环境、请求数、场景数、套件数 `suites` 与 `revision`。 |
| `list_requests` | 用 `project_id` 查看请求 ID、方法和来源。`module_id` 为空字符串表示默认模块，`quick` 为真表示快捷请求。`has_request_schema` 和 `has_response_schema` 表示是否填写了请求和响应结构，`validate_response` 表示是否启用响应校验。省略结构原文和示例。 |
| `list_scenarios` | 用 `project_id` 取得场景、执行摘要和套件列表。每个套件包含 `id`、`name`、有序的 `scene_ids` 和 `stop_on_fail`。 |
| `get_request_contract` | 用 `project_id`、`request_id` 查看请求和响应的字段路径、类型、必填标记以及响应校验开关。 |
| `validate_example` | 用 `project_id`、`request_id`、`side` 和 `example` 离线校验脱敏 JSON 样例。 |
| `plan_scenario` | 用 `project_id`、`scenario_id` 查看分支、循环、每行开销、总量和当前权限限制。 |
| `list_reports` / `get_report` | 列出本地报告。用 `scene_id` 定位场景，按 `suite_id` 和 `run_id` 归组套件报告。将 `project_id`、`report_id` 传给 `get_report` 查阅计时及前 500 条步骤结果的状态、耗时和失败断言序号。行号、步骤号、迭代号 `iteration` 与失败断言序号从 1 开始。 |
| `preview_curl` | 用 `curl` 静态解析一条命令。只返回摘要和警告，绝不调用 shell、读附件、保存或发送。 |
| `create_project` | 仅在允许写入、未限定单个项目时可用。用 `name` 新建空项目。 |
| `import_curl` | 提供 `name`、`curl` 和可选 `folder`，在默认模块中新增未发送的请求。遇到解析警告、附件或识别出的凭据时拒绝保存，需在桌面端核对。 |
| `save_request` | 提供 `name`、`url` 在默认模块中新建接口。提供 `request_id` 局部修改，保留原模块及快捷请求标记。可传 `method`、`folder`、`headers`、`body_kind`、`body`、`expected_status`。请求头对象整体替换。状态码参数将原状态码断言替换成一条相等断言，保留状态码提取规则。 |
| `create_scenario` | 用 `name` 和有序请求 ID 数组 `steps` 保存场景，不会运行。 |
| `run_request` / `run_scenario` | 传 `request_id` 或 `scenario_id` 运行。仅返回本次结果，不写入历史或本地报告。 |

提供正文时，`body_kind` 应为 `text`、`json` 或 `xml`。不发送正文时可选 `none`。在桌面端设置请求与响应结构、响应校验、场景分支和循环。`save_request` 与 `create_scenario` 不接受这些设置。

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

`run_request` 的 `response_valid` 为 `true` 表示响应结构匹配，为 `false` 表示校验未通过，为 `null` 表示本次没有执行结构校验。结构校验排在普通断言后，计入断言总数 `checks`。例如，状态码断言通过但结构校验失败时，可能得到 `{"status":200,"response_valid":false,"checks":2,"failed_checks":[2]}`。其中 `failed_checks` 列出失败断言的序号。

## 四、离线核对请求与响应

`get_request_contract`、`validate_example` 和 `plan_scenario` 都返回本次读取的 `revision`。三者都可以传入 `revision`，版本不一致时返回工具错误。建议先用 `list_projects` 获取版本，后续检查都带上它。三个工具不发送请求，不保存样例、历史或报告。

例如，先向 `get_request_contract` 传入项目和请求 ID，查看 `request` 或 `response` 中的 `defined` 与 `fields`。路径 `$` 表示根节点，`$.items[*].qty` 表示数组元素的数量字段。`type` 为声明类型，未声明时为 `null`。`required` 表示上级对象是否要求该字段，`nullable` 记录同名标记。每侧最多列出 128 个节点，含根节点。常见凭据名、只写字段、密码格式、无法安全展示的名称及复杂组合结构会省略，省略或超限时 `partial` 为真。摘要不包含模型名、示例、默认值和枚举值。

如需检查请求样例，将以下参数传给 `validate_example`。替换为实际的 ID 和版本，检查响应时将 `side` 改为 `response`。

```json
{
  "project_id": "<项目 ID>",
  "request_id": "<请求 ID>",
  "revision": 1,
  "side": "request",
  "example": "{\"items\":[{\"qty\":2}]}"
}
```

`example` 必须是完整的 JSON 文本，按 UTF-8 计最多 256 KiB，不展开变量。校验使用桌面端相同的结构规则及项目内模型，不受自动响应校验开关影响。未填写所选结构时返回工具错误。校验不通过时 `valid` 为假。只有首个失败路径也出现在公开摘要中时才返回 `field`，否则该项为 `null`。遇到无效 JSON、定义异常或无法定位的失败，请在桌面端核对。

## 五、执行前核对场景

先调用 `list_scenarios`。场景中的 `steps` 按顺序列出请求 ID，`execution` 按相同顺序给出每一步的设置。套件列表仅供查询，`run_scenario` 每次只运行指定场景，不会连带运行套件中的其他场景。

| 字段 | 如何核对 |
| --- | --- |
| `rows` | 关联静态数据时采用该数据集的行数。绑定缺失、重复或空表时返回 0 并禁止运行。未绑定且无内嵌数据时按 1 行执行。 |
| `execution` | 每步返回是否停用 `disabled`、是否有条件 `conditional`、是否为 ELSE 分支 `is_else`、单步重复次数 `repeat` 和每次执行前的等待 `delay_ms`。单条条件、组合条件和 ELSE 均标记为 `conditional: true`，省略条件组内容、变量名与比较值。 |
| `execution[].loop_steps`、`execution[].loop_count` | 在循环起点给出连续步数（含当前步骤）和总轮数。其余步骤均返回两个 0，包括循环内的后续步骤。 |
| `planned_positions` | 展开全部数据行与循环后的步骤位置数，包含停用步骤，单步重复只占一个位置。 |
| `planned_steps` | 全部数据行与循环的计划请求数上限，忽略停用步骤，计入单步重复和 IF、ELSE 两个分支。 |
| `planned_wait_ms` | 全部数据行的配置等待时间上限，包含步骤延时和请求本身的前置等待，不包含网络耗时。 |

例如，两行数据各执行两轮，每轮第一步执行三次，第二步按条件执行一次，第三步停用。共访问 2 × 2 × 3 = 12 个位置，计划发送 2 × 2 × (3 + 1) = 16 次请求。若只在第一步每次等待 250 毫秒，`planned_wait_ms` 为 3,000。实际发送次数可能因条件、失败或取消而减少。`skip` 也会占一条报告记录。

再用 `plan_scenario` 检查指定场景。预检只计算上限，不判断条件是否成立，不返回条件、数据行的原文或目标地址。

| 预检字段 | 如何核对 |
| --- | --- |
| `steps`、`step_count`、`truncated` | 按设计顺序最多展示前 100 步，序号从 1 开始。截断时总数和总开销仍按完整场景计算。 |
| `steps[].branch`、`loop`、`rounds` | 分支分别标为 `always`、`if` 或 `else`。循环用首末步骤序号表示，含两端。未循环时范围为 `null`，轮数为 1。 |
| `steps[].max_calls_per_row`、`wait_ms_per_row` | 单步每行最大请求数和配置等待毫秒数，包含重复及循环，停用步骤两项均为 0。 |
| `per_row` | 每行的位置数 `positions`、请求数上限 `max_calls` 和等待毫秒数 `wait_ms`。上例每行分别为 6、8 和 1,500。 |
| `within_limits`、`run_enabled`、`requests_allowed` | 分别表示总量合规、配置了允许来源、所有启用步骤均符合来源及请求限制。未启用联网或总量超限时最后一项为 `null`。三者均为真也不代表实际发送已获用户授权或一定成功。 |

任一计划值为 `null` 时，请在桌面端核对数据绑定、步骤配置和接口引用。MCP 要求 `planned_positions` 和 `planned_steps` 各为 1 至 100，`planned_wait_ms` 小于 120,000。所有可能执行的请求均需符合来源和文件限制，包括有条件的步骤。实际发送前仍需核对项目版本和目标来源。

## 六、读取套件报告

用 `list_reports` 找到同一次套件运行的报告，再用 `get_report` 查看详情。早期报告可能缺少关联标识。单独运行的场景和早期报告中的套件计时、并发字段可能为 `null`。

| 详情字段 | 含义 |
| --- | --- |
| `steps[].cycle` | 与 `run_scenario` 一致，循环轮次从 1 开始，0 表示未循环。每轮的单步重复序号 `iteration` 重新从 1 开始 |
| `steps[].elapsed_us` | 单次请求耗时，单位为微秒 |
| `duration_us` | 本场景总耗时，含等待，单位为微秒 |
| `suite_duration_us` | 整轮套件从开始到结束的微秒数。同一轮的每份报告都记录这个值，统计时只取一次 |
| `suite_parallelism` | 本轮可同时运行的场景数上限，1 表示串行 |

例如两个场景同时开始，各用 2 秒，整轮套件也只需约 2 秒。统计整轮耗时时直接读取 `suite_duration_us`。缺失时不要用各场景耗时之和代替。

## 七、边界与排障

排障时先核对连接是否已初始化，再检查工具可见性与项目版本。

- 标准输出仅写逐行 JSON-RPC。支持协商 `2025-11-25`、`2025-06-18`、`2025-03-26` 和 `2024-11-05`，客户端提出其他版本时服务端回复 `2025-11-25`。进程支持 [MCP stdio](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports)、[初始化协商](https://modelcontextprotocol.io/specification/2025-11-25/basic/lifecycle)、[工具发现与调用](https://modelcontextprotocol.io/specification/2025-11-25/server/tools) 和 [取消通知](https://modelcontextprotocol.io/specification/2025-11-25/basic/utilities/cancellation)。输入单行上限 1 MiB，同时最多 4 个工具调用。
- 工具成功时，`result.structuredContent` 中包含结构化结果，`result.content` 同时提供文本。工具错误检查 `result.isError`，协议错误检查顶层 `error`。
- 外部客户端会收到项目名称、环境名称、接口名称、来源和结果摘要。不要在名称中写入隐私数据。原始路径、请求头值、正文、环境变量值、断言实际值和错误原文均不返回。客户端可能记录参数，请勿把真实凭据写入命令或工具参数。
- 禁止使用二进制文件和表单附件。允许绝对地址、`/path` 和 `{{baseUrl}}/path`，运行前固定来源，路径和查询参数仍可使用变量。MCP 禁用自动跳转，不允许覆盖 `Host` 或使用动态请求头名称。单个请求网络超时上限 60 秒，整次运行上限 120 秒，包含配置的等待时间。停止或超时无法撤销服务端已处理的操作。
- 若客户端缺少某项工具，先检查启动进程的环境变量和 `tools/list`，再对照[对外接口导航](../01-overview/02-public-api-catalog.md)。使用 `cargo test --locked -p apikit-core --lib mcp::` 可运行隔离数据库和本机回环服务测试。
