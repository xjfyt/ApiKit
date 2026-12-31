# 调试模型响应

用「示例商店 → 模型响应 → Responses · 流式」试发一次。示例服务在本机模拟回答，会先返回元数据，再逐段发送正文和用量。切到「耗时」可以看到收到响应头和首段文字之间的间隔。切回「模型输出」，上滚暂停跟随，点「继续跟随」回到底部。点「停止」或按 Esc 后仍可查看已接收的片段。

![本机 Responses 示例](images/model.png)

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

流式原文预览最多展示前 256 KiB，最终响应使用通常的预览规则。单条 SSE 事件上限 1 MiB，聚合内容上限 2 MiB，非流式 JSON 识别上限 8 MiB。富文本排版最多处理 256 KiB 或 32,768 个解析事件。超限或遇到异常时可切换到原文，并检查接收状态。页面关闭或重新发送后，请勿依赖历史记录恢复模型正文。

## 对比前后响应

同一标签收到两次结果后可以点「对比」。JSON 按字段路径和数组下标比较，忽略对象键顺序。文本按行比较。对比基准仅保留在这个标签的内存中，关闭标签后释放。超过 1 MiB、截断或二进制的响应仅比较指标。最多展示 1,024 项变化。

![JSON 对比](images/compare.png)
