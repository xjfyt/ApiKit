# 调试模型响应

用「示例商店 → 模型响应 → Responses · 流式」试发一次。示例服务在本机模拟回答，会先返回元数据，再逐段发送正文和用量。切到「耗时」可以看到收到响应头和首段文字之间的间隔。切回「模型输出」，上滚暂停跟随，点「继续跟随」回到底部。点「停止」或按 Esc 后仍可查看已接收的片段。

![本机 Responses 示例](images/model.png)

## 同时看正文和 SSE

「模型输出」默认将正文和事件流并排显示。两边分别滚动，拖动中线可以调整比例。点「SSE 分屏」收起事件后，正文占满整栏。再次发送时该标签保留分屏开关和宽度。需要通览事件时切到「SSE 事件」，普通事件流也可直接使用这个视图。

每行显示事件序号、到达时间、与上一条的间隔和数据摘要。到达时间从请求开始计，多个事件在同一个数据块中到达时，间隔可能是零。点任一事件可固定详情，检查事件名、ID、数据和 JSON 格式化结果。暂停跟随只影响显示，网络接收仍在继续。点「原文」可查看包含 `event:`、`data:` 等字段的响应文本。

## 自动识别

发普通 HTTP 请求即可，在目标接口要求的请求体中配置模型、输入和流式开关。解析器依据返回结构识别协议，自定义域名、兼容服务和本机代理都能使用。ApiKit 自身不调用额外的模型。以下链接指向各协议的参考资料。

| 响应格式 | 非流式 JSON | 流式 SSE |
| --- | --- | --- |
| [OpenAI Chat Completions](https://developers.openai.com/api/reference/resources/chat/subresources/completions/streaming-events) | choices 中的 message | delta、结束原因和用量 |
| [OpenAI Responses](https://developers.openai.com/api/reference/resources/responses/streaming-events) | output 中的消息和内容块 | output_text 增量与最终结果合并 |
| [Anthropic Messages](https://platform.claude.com/docs/en/build-with-claude/streaming) | content 内容块 | message 和 content_block 事件 |
| [Gemini generateContent](https://ai.google.dev/api/generate-content) | candidates 中的 parts | SSE 格式的增量响应 |

- **正文**在本地排版 Markdown。标题、列表、引用、表格、行内代码和代码块支持深浅色。代码块右上角可以单独复制。[查看深色效果](images/model-dark.png)
- **源码**显示合并后的正文文本。查找功能也使用文本视图。服务端显式返回思考文本、摘要或工具调用时会出现独立分区。工具参数仅供检查，程序不会执行调用或加载外链图片。
- **原文**显示原始 JSON 或 SSE 文本。另存按钮保存 HTTP 客户端解压后已接收的正文。向外分享前先检查其中的敏感数据。
- 普通 API 响应继续使用原有视图。未识别的协议、未展示的内容块、多候选输出等，均可在原文中核对。

## 工具调用与决策

在「示例商店 → 可视化示例」发送「Agent · 查库存」。在「Agent」中展开步骤，左边看调用参数，右边看服务端提供的结果。点击「首次到达」下的 SSE 编号可定位原始事件，关闭详情返回该步骤。步骤时间表示客户端首次看到该调用的时间，无法据此推算工具运行耗时。

![Agent 时间线](images/agent.png)

识别 [Responses 工具调用](https://developers.openai.com/api/docs/guides/function-calling)、Chat 工具增量、Anthropic 工具块，以及以 JSON 或 SSE 返回的部分 [Agents SDK 事件](https://openai.github.io/openai-agents-python/ref/stream_events/)。按调用 ID 等字段关联参数和输出。客户端不会执行工具，也不会自行查询其他步骤。若后端只返回参数，则仅展示参数。

「决策」识别 [System One](https://docs.system-one.dev/zh-CN/docs/api) 的多题响应。Choice 展示选项和候选概率，Score 展示期望分及分布，Noul 展示为真概率。置信度与候选分值分开显示。通用决策视图支持部分直接 JSON 和完整模型正文中的结构化结果，例如包含 `decision`、`confidence` 和 `reason` 的对象。通用字段按结构推断，原文始终可查。

![System One 多题结果](images/systemone.png)

## 图片与视频

- [图片生成](https://developers.openai.com/api/docs/guides/image-generation)支持 Images 响应中的 Base64、Responses 的图片生成结果与可识别的 SSE 预览帧，以及直接返回的 PNG、JPEG 和 WebP。缩略图用于切换，点「保存原图」导出原始图片字节。
- [视频生成](https://developers.openai.com/api/docs/guides/video-generation)显示服务端返回的任务 ID、状态、进度、规格与错误。在兼容的接口地址下可生成状态查询或成片下载草稿。示例提供 4 秒本地 MP4，点击「保存并播放」后才调用系统播放器。仅支持通过容器检查、自带音视频数据的非分段 MP4，其他格式可另存原始响应。
- 远程图片链接与视频后续请求均须手动发送。临时 GET 标签不自动继承原请求的自定义头或鉴权，不自动保存草稿和历史。发送前请确认目标、当前环境的 Cookie 和所需授权。签名链接可能包含私密信息。

## 耗时怎么读

![本机请求耗时](images/time.png)

点击状态旁的时钟或「耗时」标签。所有里程碑从开始发送第一跳算起，含同源重定向。前置等待、本地校验和初始化不计入请求总耗时。低于 1 毫秒的观测值显示为 `<1 ms`，没有观测到的值显示为横线或标明连接复用。

| 指标 | 口径 |
| --- | --- |
| 连接时间 | 各次新连接的累计时间，包含适用的 DNS、TCP、代理协商与 TLS。DNS 单列展示，已包含在连接时间里 |
| 收到响应头 | 收到最终响应头时的累计耗时，含连接、上传和服务端等待 |
| 首个正文块 | HTTP 客户端取得第一个非空解压数据块的时间。它可能只包含元数据 |
| 首 Token / TTFT | 首次解析到非空白的正文增量。忽略单独的角色、思考摘要及工具事件。非流式和无文字的返回不推算 |
| 读取时间 | 最终响应头到正文接收完毕或停止，包含服务端继续生成内容的等待时间 |
| 总耗时 | 从首次发送到读取结束或中止。上面的累计时点和部分区间有重叠，不应相加 |

Token 数依据服务端报告。未收到用量时不按字符数估算。若服务端合并事件、压缩或代理缓冲，首 Token 表示客户端看到正文的时刻。示例请求的用量是固定的演示数据，耗时由本机传输实际测得。

## 显示与资源限制

HTTP 正文接收上限为 64 MiB。流式原文实时预览展示前 256 KiB。事件列表滚动保留最近 4,096 条、合计最多 16 MiB，单条事件最大 16 MiB。模型正文等聚合内容上限 2 MiB，非流式模型 JSON 识别上限 8 MiB。Markdown 排版最多处理 256 KiB 或 32,768 个解析事件。

工具和决策面板只分析不超过 1 MiB 的 JSON 或单条事件。最多展示 64 个步骤，单个输入或输出保留 8 KiB。System One 最多展示 32 个问题，每题最多 16 个候选。每次响应最多预览 12 张图片，单张至多 1,600 万像素，最长边不超过 8,192 像素。超限时可查看原文或另存已接收的字节。关闭标签或重新发送后，历史记录不会恢复响应正文。

## 对比前后响应

同一标签收到两次结果后可以点「对比」。JSON 按字段路径和数组下标比较，忽略对象键顺序。文本按行比较。对比基准仅保留在这个标签的内存中，关闭标签后释放。超过 1 MiB、截断或二进制的响应仅比较指标。最多展示 1,024 项变化。

![JSON 对比](images/compare.png)
