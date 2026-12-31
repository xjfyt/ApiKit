//! Fixed examples for inspecting model responses offline. Only the protocol
//! route and the stream switch affect the reply. Nothing is sent upstream.
use super::{DEMO_ENV_ID, DEMO_ID, Reply, reply, request, rule, visual};
use apikit_core::{Project, Request, Row};
use http_body_util::BodyExt;
use hyper::{
    Response,
    body::{Body, Bytes, Frame},
};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    convert::Infallible,
    future::Future,
    pin::Pin,
    task::{Context, Poll},
    time::Duration,
};
use tokio::time::{Sleep, sleep};

const FOLDER: &str = "模型响应";
pub(super) const ID_PREFIX: &str = "apikit-demo-model-";
const MODEL: &str = "apikit-local-demo";
const PROMPT: &str = "预算 50 元，帮我挑一套笔记本和笔袋，列出单价和余款。";
// Synthetic usage counts travel in the provider payload. The UI measures
// latency independently, just as it does for a real server.
const INPUT: u64 = 32;
const OUTPUT: u64 = 128;
const PIECES: &[&str] = &[
    "## 50 元",
    "文具搭配\n\n",
    "笔记本和笔袋",
    "各买一件，",
    "合计 **45.80 元**，",
    "还剩 **4.20 元**。\n\n",
    "| 商品 | 编号 | 单价 |\n",
    "| :--- | :--- | ---: |\n",
    "| 雾蓝方格笔记本 ",
    "| A17 | ¥19.90 |\n",
    "| 浅灰帆布笔袋 ",
    "| B12 | ¥25.90 |\n\n",
    "### 下单前\n\n",
    "- 确认两款商品",
    "都有库存。\n",
    "- 用 `priceCents` ",
    "按分计算，",
    "最后再转成元。\n\n",
    "```javascript\n",
    "const total = ",
    "1990 + 2590;\n",
    "const balance = ",
    "(5000 - total) / 100;\n",
    "```\n\n",
    "> 本机示例",
    "仅演示响应格式，",
    "不会创建订单。",
];

#[derive(Clone, Copy)]
pub(super) enum Protocol {
    Responses,
    Chat,
    Messages,
}

const PROTOCOLS: [Protocol; 3] = [Protocol::Responses, Protocol::Chat, Protocol::Messages];

/// Upgrade only the built-in loopback project. Never rewrite a request or
/// recreate individual examples a user has removed, moved or renamed.
pub fn add_model_examples(project: &mut Project) -> bool {
    if project.id != DEMO_ID || project.active_env != DEMO_ENV_ID {
        return false;
    }
    let Some(env) = project.environments.iter().find(|e| e.id == DEMO_ENV_ID) else {
        return false;
    };
    let mut bases = env.vars.iter().filter(|v| v.enabled && v.key == "baseUrl");
    let port = bases
        .next()
        .and_then(|v| v.value.strip_prefix("http://127.0.0.1:"))
        .and_then(|s| s.parse::<u16>().ok());
    if !matches!(port, Some(1..)) || bases.next().is_some() {
        return false;
    }

    let models = [true, false]
        .into_iter()
        .flat_map(|stream| PROTOCOLS.map(|p| p.sample(stream)));
    let added_models = add_group(project, FOLDER, ID_PREFIX, models);
    let added_visuals = add_group(
        project,
        visual::FOLDER,
        visual::ID_PREFIX,
        visual::samples(),
    );
    added_models || added_visuals
}

// Upgrade each group independently. An older shop can already have the
// model samples, including locally renamed or moved requests.
fn add_group(
    project: &mut Project,
    folder: &str,
    prefix: &str,
    requests: impl Iterator<Item = Request>,
) -> bool {
    if project.folders.iter().any(|f| f == folder)
        || project
            .requests
            .iter()
            .any(|r| r.folder == folder || r.id.starts_with(prefix))
    {
        return false;
    }
    project.folders.push(folder.into());
    project.requests.extend(requests);
    true
}

impl Protocol {
    fn path(self) -> &'static str {
        match self {
            Self::Responses => "/v1/responses",
            Self::Chat => "/v1/chat/completions",
            Self::Messages => "/v1/messages",
        }
    }

    pub(super) fn for_path(path: &str) -> Option<Self> {
        PROTOCOLS.into_iter().find(|p| p.path() == path)
    }

    fn sample(self, stream: bool) -> Request {
        let (name, protocol) = match self {
            Self::Responses => ("Responses", "OpenAI Responses"),
            Self::Chat => ("Chat", "OpenAI Chat Completions"),
            Self::Messages => ("Anthropic", "Anthropic Messages"),
        };
        let mut body = json!({"model": MODEL, "stream": stream});
        match self {
            Self::Responses => body["input"] = json!(PROMPT),
            Self::Chat | Self::Messages => {
                body["messages"] = json!([{"role":"user", "content":PROMPT}]);
                if matches!(self, Self::Messages) {
                    body["max_tokens"] = json!(512);
                } else if stream {
                    body["stream_options"] = json!({"include_usage":true});
                }
            }
        }
        let mode = if stream { "流式" } else { "JSON" };
        let mut req = request(
            FOLDER,
            &format!("{name} · {mode}"),
            "POST",
            self.path(),
            &format!(
                "{protocol} 本机示例。将 stream 设为 true 分段返回，设为 false 一次返回。正文和用量为固定示例，无需密钥。"
            ),
            &format!("{body:#}"),
        );
        req.id = format!("{ID_PREFIX}{name}-{stream}");
        req.headers[0].value = "application/json, text/event-stream".into();
        if matches!(self, Self::Messages) {
            req.headers
                .push(Row::new("anthropic-version", "2023-06-01"));
        }
        if !stream {
            req.example = format!("{:#}", self.payload());
        }
        req.rules.push(rule("status", "", "eq", "200"));
        req
    }

    fn payload(self) -> Value {
        let text = PIECES.concat();
        match self {
            Self::Chat => json!({
                "id":"chatcmpl_demo", "object":"chat.completion", "created":1798761600, "model":MODEL,
                "choices":[{"index":0, "message":{"role":"assistant","content":text},"finish_reason":"stop"}],
                "usage":{"prompt_tokens":INPUT,"completion_tokens":OUTPUT,"total_tokens":INPUT+OUTPUT}
            }),
            Self::Responses => json!({
                "id":"resp_demo","object":"response","model":MODEL,"status":"completed",
                "output":[{"type":"message","id":"msg_demo","role":"assistant","status":"completed",
                    "content":[{"type":"output_text","text":text,"annotations":[]}]}],
                "usage":{"input_tokens":INPUT,"output_tokens":OUTPUT,"total_tokens":INPUT+OUTPUT}
            }),
            Self::Messages => json!({
                "id":"msg_demo","type":"message","model":MODEL,"role":"assistant",
                "content":[{"type":"text","text":text}],"stop_reason":"end_turn","stop_sequence":null,
                "usage":{"input_tokens":INPUT,"output_tokens":OUTPUT}
            }),
        }
    }

    pub(super) async fn serve(self, body: &Value) -> Reply {
        let stream = match body.get("stream") {
            Some(Value::Bool(stream)) => *stream,
            None if body.is_object() => false,
            _ => return reply(400, json!({"error":"请发送 JSON 对象，stream 应为布尔值"})),
        };
        // Keep header, first visible text and completion observably distinct.
        sleep(Duration::from_millis(120)).await;
        if !stream {
            return reply(200, self.payload());
        }
        self.events().reply()
    }

    fn events(self) -> Replay {
        let mut replay = Replay::default();
        match self {
            Self::Responses => {
                let completed = self.payload();
                replay.response_start(&completed);
                replay.response_message(completed, 0, PIECES);
            }
            Self::Chat => replay.chat(self.payload()),
            Self::Messages => replay.messages(self.payload()),
        }
        replay
    }
}

// The stream is driven by HTTP body polling. Cancellation or disconnect
// drops the pending sleep and all remaining frames, with no producer task.
#[derive(Default)]
pub(super) struct Replay {
    frames: VecDeque<(u64, Bytes)>,
    timer: Option<Pin<Box<Sleep>>>,
}

impl Replay {
    pub(super) fn reply(self) -> Reply {
        Response::builder()
            .header("Content-Type", "text/event-stream; charset=utf-8")
            .header("Cache-Control", "no-store")
            .header("X-ApiKit-Demo", "shop")
            .body(self.boxed())
            .expect("static response headers")
    }

    pub(super) fn event(&mut self, delay_ms: u64, mut payload: Value) {
        let mut frame = String::new();
        if let Some(kind) = payload["type"].as_str() {
            frame = format!("event: {kind}\n");
            if kind.starts_with("response.") {
                payload["sequence_number"] = json!(self.frames.len());
            }
        }
        frame.push_str(&format!("data: {payload}\n\n"));
        self.frame(delay_ms, frame);
    }

    pub(super) fn frame(&mut self, delay_ms: u64, frame: String) {
        self.frames.push_back((delay_ms, Bytes::from(frame)));
    }

    fn text(&mut self, pieces: &[&str], delta: impl Fn(&str) -> Value) {
        for (i, piece) in pieces.iter().enumerate() {
            self.event(if i == 0 { 240 } else { 95 }, delta(piece));
        }
    }

    fn chat(&mut self, completed: Value) {
        let chunk = |delta: Value, finish: Option<&str>| {
            json!({
                "id":completed["id"],"object":"chat.completion.chunk","created":completed["created"],"model":MODEL,
                "choices":[{"index":0,"delta":delta,"finish_reason":finish}],"usage":null
            })
        };
        self.event(0, chunk(json!({"role":"assistant","content":""}), None));
        self.text(PIECES, |part| chunk(json!({"content":part}), None));
        self.event(60, chunk(json!({}), Some("stop")));
        self.event(0, json!({
            "id":completed["id"],"object":"chat.completion.chunk","created":completed["created"],
            "model":MODEL,"choices":[],"usage":completed["usage"]
        }));
        self.frames
            .push_back((0, Bytes::from_static(b"data: [DONE]\n\n")));
    }

    pub(super) fn response_start(&mut self, completed: &Value) {
        let mut start = completed.clone();
        start["output"] = json!([]);
        start["status"] = json!("in_progress");
        start["usage"] = Value::Null;
        self.event(0, json!({"type":"response.created","response":start}));
    }

    pub(super) fn response_message(&mut self, completed: Value, index: usize, pieces: &[&str]) {
        let item = &completed["output"][index];
        let part = &item["content"][0];
        self.event(0, json!({"type":"response.output_item.added","output_index":index,
            "item":{"id":item["id"],"type":"message","role":"assistant","status":"in_progress","content":[]}}));
        self.event(0, json!({"type":"response.content_part.added","output_index":index,
            "item_id":item["id"],"content_index":0,"part":{"type":"output_text","text":"","annotations":[]}}));
        self.text(pieces, |piece| {
            json!({"type":"response.output_text.delta","output_index":index,
            "item_id":item["id"],"content_index":0,"delta":piece,"logprobs":[]})
        });
        self.event(
            60,
            json!({"type":"response.output_text.done","output_index":index,
            "item_id":item["id"],"content_index":0,"text":part["text"],"logprobs":[]}),
        );
        self.event(
            0,
            json!({"type":"response.content_part.done","output_index":index,
            "item_id":item["id"],"content_index":0,"part":part}),
        );
        self.event(
            0,
            json!({"type":"response.output_item.done","output_index":index,"item":item}),
        );
        self.event(0, json!({"type":"response.completed","response":completed}));
    }

    fn messages(&mut self, mut start: Value) {
        start["content"] = json!([]);
        start["stop_reason"] = Value::Null;
        start["usage"]["output_tokens"] = json!(0);
        self.event(0, json!({"type":"message_start","message":start}));
        self.event(0, json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}));
        self.text(PIECES, |piece| json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":piece}}));
        self.event(60, json!({"type":"content_block_stop","index":0}));
        self.event(
            0,
            json!({"type":"message_delta","delta":{"stop_reason":"end_turn","stop_sequence":null},
            "usage":{"output_tokens":OUTPUT}}),
        );
        self.event(0, json!({"type":"message_stop"}));
    }
}

impl Body for Replay {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Self::Data>, Self::Error>>> {
        let Some(&(delay, _)) = self.frames.front() else {
            return Poll::Ready(None);
        };
        if delay > 0 {
            let timer = self
                .timer
                .get_or_insert_with(|| Box::pin(sleep(Duration::from_millis(delay))));
            std::task::ready!(timer.as_mut().poll(cx));
            self.timer = None;
        }
        Poll::Ready(
            self.frames
                .pop_front()
                .map(|(_, bytes)| Ok(Frame::data(bytes))),
        )
    }
}

#[cfg(test)]
mod tests;
