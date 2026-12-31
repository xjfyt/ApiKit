//! Visual fixtures run entirely on the loopback server. All bodies here are
//! fixed. No input controls a path, runs a tool or triggers an outbound request.

use super::{Reply, models::Replay, reply, request, rule};
use apikit_core::Request;
use base64::{Engine, engine::general_purpose::STANDARD};
use http_body_util::{BodyExt, Full};
use hyper::{Response, body::Bytes};
use serde_json::{Value, json};

pub(super) const FOLDER: &str = "可视化示例";
pub(super) const ID_PREFIX: &str = "apikit-demo-visual-";
// Keep the JSON reply under 256 KiB while retaining a high-DPI preview.
const IMAGE: &[u8] = include_bytes!("../../assets/icon-384.png");
const SWIFT: &[u8] = include_bytes!("../../assets/clients/swift.png");
const VIDEO: &[u8] = include_bytes!("preview.mp4");
const JSON: &str = "application/json";
const SSE: &str = "text/event-stream";

// Keep the generated request and its exact method/path dispatch together.
struct Sample {
    id: &'static str,
    name: &'static str,
    description: &'static str,
    path: &'static str,
    input: Option<fn() -> Value>,
    accept: &'static str,
    respond: fn() -> Reply,
}

impl Sample {
    fn method(&self) -> &'static str {
        if self.input.is_some() { "POST" } else { "GET" }
    }

    fn request(&self) -> Request {
        let body = self
            .input
            .map(|input| format!("{:#}", input()))
            .unwrap_or_default();
        let mut req = request(
            FOLDER,
            self.name,
            self.method(),
            self.path,
            self.description,
            &body,
        );
        req.id = format!("{ID_PREFIX}{}", self.id);
        req.headers[0].value = self.accept.into();
        req.rules.push(rule("status", "", "eq", "200"));
        req
    }
}

const SAMPLES: &[Sample] = &[
    Sample {
        id: "agent",
        name: "Agent · 查库存",
        description: "本机模拟 Agent 回放。用 Responses 事件展示工具参数、库存结果和 Markdown 答复，不执行工具。",
        path: "/agent/responses",
        input: Some(|| {
            json!({
                "model":"apikit-local-demo", "stream":true, "input":"雾蓝方格笔记本还剩多少？买两本多少钱？",
                "tools":[{"type":"function", "name":"lookup_stock", "description":"按 SKU 查询库存和单价",
                    "parameters":{"type":"object", "properties":{"sku":{"type":"string"}}, "required":["sku"]}}]
            })
        }),
        accept: SSE,
        respond: agent,
    },
    Sample {
        id: "systemone",
        name: "System One · 库存评估",
        description: "本机模拟 System One 的 Choice、Score、Noul 三种结果。模型名和概率仅供演示，无需密钥。",
        path: "/v1/systemone",
        input: Some(|| {
            json!({
                "model":"apikit-local-demo",
                "state":{"sku":"B12","stock":8,"lead_days":5,"daily_sales":3,"other_stock":0},
                "questions":{
                    "route":{"type":"choice","instructions":"选择补货方式。",
                        "criteria":{"采购":"向工厂补货","调拨":"从其他仓库调货"}},
                    "urgency":{"type":"score","instructions":"评估补货紧急程度。",
                        "criteria":["暂缓","本周内","今天"]},
                    "shortage":{"type":"noul","instructions":"按当前销量，到货前是否会缺货？"}
                }
            })
        }),
        accept: JSON,
        respond: system_one,
    },
    Sample {
        id: "decision",
        name: "决策 · 补货建议",
        description: "通用决策 JSON 示例。比较备选方案、置信度和建议操作，结果固定，不会提交采购单。",
        path: "/decisions",
        input: Some(|| json!({"sku":"B12","stock":8,"lead_days":5,"daily_sales":3})),
        accept: JSON,
        respond: decision,
    },
    Sample {
        id: "images",
        name: "图片 · 生成图标",
        description: "模拟 Images 返回的两张 Base64 图片。切换查看内置的 ApiKit 和 Swift 图标，无需联网。",
        path: "/v1/images/generations",
        input: Some(
            || json!({"model":"apikit-image-demo","prompt":"展示 ApiKit 与 Swift 图标","n":2}),
        ),
        accept: JSON,
        respond: image,
    },
    Sample {
        id: "video",
        name: "视频 · 生成进度",
        description: "本机模拟视频任务，进度固定在 62%。可另发「视频 · 查看结果」体验完成状态。",
        path: "/v1/videos",
        input: Some(
            || json!({"model":"apikit-video-demo","prompt":"蓝色背景上，光点沿网络节点流动","seconds":"4"}),
        ),
        accept: JSON,
        respond: || video(false),
    },
    Sample {
        id: "video-status",
        name: "视频 · 查看结果",
        description: "本机模拟视频任务完成后的状态。发送「视频 · 获取样片」获取对应的 MP4 文件。",
        path: "/v1/videos/video_demo",
        input: None,
        accept: JSON,
        respond: || video(true),
    },
    Sample {
        id: "video-content",
        name: "视频 · 获取样片",
        description: "直接返回内置的 4 秒无声 MP4 样片。可单独发送，无需先创建视频任务。",
        path: "/v1/videos/video_demo/content",
        input: None,
        accept: "video/mp4",
        respond: || {
            Response::builder()
                .header("Content-Type", "video/mp4")
                .header("Cache-Control", "no-store")
                .header("X-ApiKit-Demo", "shop")
                .body(Full::new(Bytes::from_static(VIDEO)).boxed())
                .expect("static video headers")
        },
    },
    Sample {
        id: "events",
        name: "SSE · 订单物流",
        description: "通用事件流。观察订单从配货到签收的四个事件及其到达时间，不会修改订单。",
        path: "/orders/1001/events",
        input: None,
        accept: SSE,
        respond: events,
    },
];

pub(super) fn samples() -> impl Iterator<Item = Request> {
    SAMPLES.iter().map(Sample::request)
}

pub(super) fn serve(method: &str, path: &str) -> Option<Reply> {
    let sample = SAMPLES
        .iter()
        .find(|s| s.method() == method && s.path == path)?;
    Some((sample.respond)())
}

fn agent() -> Reply {
    const PIECES: &[&str] = &[
        "## 库存查询结果\n\n",
        "雾蓝方格笔记本",
        "还剩 **12 件**，",
        "可以购买两本。\n\n",
        "- 商品编号：`A17`\n",
        "- 单价：¥19.90\n",
        "- 两本合计：",
        "**¥39.80**\n\n",
        "> 仅查询库存，",
        "未创建订单。",
    ];
    let parts = [r#"{"sku":"#, r#""A17"}"#];
    let args = parts.concat();
    let stock = json!({"sku":"A17","stock":12,"priceCents":1990,"currency":"CNY"});
    let call = json!({"id":"fc_demo","type":"function_call","call_id":"call_demo",
        "name":"lookup_stock","arguments":args,"status":"completed"});
    let result = json!({"id":"fco_demo","type":"function_call_output","call_id":"call_demo",
        "output":stock.to_string(),"status":"completed"});
    let completed = json!({
        "id":"resp_agent_demo","object":"response","model":"apikit-local-demo","status":"completed",
        "output":[call,result,{"id":"msg_demo","type":"message","role":"assistant","status":"completed",
            "content":[{"type":"output_text","text":PIECES.concat(),"annotations":[]}]}],
        "usage":{"input_tokens":57,"output_tokens":89,"total_tokens":146}
    });

    let mut stream = Replay::default();
    stream.response_start(&completed);
    let mut start = call.clone();
    start["arguments"] = json!("");
    start["status"] = json!("in_progress");
    stream.event(
        140,
        json!({"type":"response.output_item.added","output_index":0,"item":start}),
    );
    for part in parts {
        stream.event(
            120,
            json!({"type":"response.function_call_arguments.delta","output_index":0,
            "item_id":call["id"],"delta":part}),
        );
    }
    stream.event(
        80,
        json!({"type":"response.function_call_arguments.done","output_index":0,
        "item_id":call["id"],"name":call["name"],"arguments":args}),
    );
    stream.event(
        60,
        json!({"type":"response.output_item.done","output_index":0,"item":call}),
    );
    stream.event(
        400,
        json!({"type":"response.output_item.done","output_index":1,"item":result}),
    );
    stream.response_message(completed, 2, PIECES);
    stream.reply()
}

// https://docs.system-one.dev/zh-CN/docs/api — synthetic HTTP answers.
// The score is probability weighted. Confidence is a separate statistic.
fn system_one() -> Reply {
    reply(
        200,
        json!({
            "model":"apikit-local-demo",
            "answers":{
                "route":{"type":"choice","choice":"采购",
                    "probabilities":{"采购":0.86,"调拨":0.14},"confidence":0.72},
                "urgency":{"type":"score","score":1.6,
                    "probabilities":{"0":0.1,"1":0.2,"2":0.7},"confidence":0.5,
                    "legend":{"0":"暂缓","1":"本周内","2":"今天"}},
                "shortage":{"type":"noul","noul":0.93}
            },
            "usage":{"input_tokens":124,"output_tokens":0}
        }),
    )
}

fn decision() -> Reply {
    reply(
        200,
        json!({
            "decision":"建议补货","confidence":0.94,
            "reason":"笔袋库存 8 件，按日均 3 件计算，5 天到货前预计需要 15 件。",
            "candidates":[{"label":"建议补货","score":0.94},{"label":"继续观察","score":0.06}],
            "actions":["复核在途库存","确认供应商交货日期"]
        }),
    )
}

fn image() -> Reply {
    reply(
        200,
        json!({
            "created":1798761600, "output_format":"png",
            "data":[
                {"b64_json":STANDARD.encode(IMAGE),"revised_prompt":"蓝色渐变背景上的白色 ApiKit 符号"},
                {"b64_json":STANDARD.encode(SWIFT),"revised_prompt":"Swift 编程语言图标"}
            ]
        }),
    )
}

fn video(completed: bool) -> Reply {
    let mut task = json!({
        "id":"video_demo","object":"video","model":"apikit-video-demo","created_at":1798761600,
        "size":"320x180","seconds":"4","status":"in_progress","progress":62,
        "prompt":"蓝色背景上，光点沿网络节点流动"
    });
    if completed {
        task["status"] = json!("completed");
        task["progress"] = json!(100);
        task["completed_at"] = json!(1798761612);
    }
    reply(200, task)
}

fn events() -> Reply {
    let mut stream = Replay::default();
    for (index, (kind, status)) in [
        ("order.packing", "配货中"),
        ("order.shipped", "已发货"),
        ("order.delivering", "派送中"),
        ("order.delivered", "已签收"),
    ]
    .into_iter()
    .enumerate()
    {
        let id = index + 1;
        let data = json!({"orderId":1001,"status":status,"progress":id*25});
        stream.frame(
            if index == 0 { 0 } else { 650 },
            format!("id: {id}\nevent: {kind}\ndata: {data}\n\n"),
        );
    }
    stream.reply()
}

// Check the actual HTTP responses in the existing replay test. This covers
// both streamed examples without introducing a second timed test run.
#[cfg(test)]
pub(super) fn verify(id: &str, response: &apikit_core::Response) {
    let sample = SAMPLES.iter().find(|s| s.id == id).unwrap();
    assert!(
        response
            .headers
            .iter()
            .any(|h| h.key.eq_ignore_ascii_case("content-type")
                && h.value.starts_with(sample.accept))
    );
    assert_eq!(response.llm.is_some(), id == "agent");
    let insight = || apikit_core::insight::inspect(response).unwrap();
    let body = || serde_json::from_str::<Value>(&response.body).unwrap();
    match id {
        "agent" => {
            let output = response.llm.as_ref().unwrap();
            assert!(output.streaming && output.complete && output.error.is_empty());
            assert!(output.first_token_ms.is_some());
            assert!(output.text.contains("12 件"));
            let steps = insight().steps;
            assert_eq!(steps.len(), 1);
            assert_eq!(steps[0].name, "lookup_stock");
            assert!(steps[0].input.contains("A17"));
            assert!(steps[0].output.contains("12"));
        }
        "systemone" => {
            let input = sample.input.unwrap()();
            let answers = insight().decision.unwrap().answers;
            assert_eq!(answers.len(), 3);
            for (key, question) in input["questions"].as_object().unwrap() {
                let answer = answers.iter().find(|a| a.id == *key).unwrap();
                assert_eq!(question["type"], answer.kind);
            }
        }
        "decision" => assert_eq!(insight().decision.unwrap().label, "建议补货"),
        "images" => {
            assert!(response.size <= 256 * 1024);
            let data = body();
            for (index, expected) in [IMAGE, SWIFT].iter().enumerate() {
                let payload = data["data"][index]["b64_json"].as_str().unwrap();
                assert!(STANDARD.decode(payload).unwrap() == *expected);
            }
        }
        "video" => assert_eq!(body()["progress"], 62),
        "video-status" => assert_eq!(body()["status"], "completed"),
        "video-content" => assert!(response.bytes == VIDEO && &VIDEO[4..8] == b"ftyp"),
        "events" => {
            let events = &response.stream.events;
            assert_eq!(events.len(), 4);
            assert_eq!(events[3].name, "order.delivered");
            assert_eq!(events[3].id, "4");
            assert!(events[3].data.contains("已签收"));
        }
        _ => unreachable!(),
    }
}

#[test]
fn routes_never_resolve_arbitrary_video_ids_or_files() {
    assert!(serve("GET", "/v1/videos/other/content").is_none());
    assert!(serve("GET", "/v1/videos/video_demo/content/extra").is_none());
    assert!(serve("POST", "/v1/videos/video_demo/content").is_none());
}
