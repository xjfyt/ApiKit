//! A disposable shop for exercising the real HTTP client, including offline.
//! The HTTP handler only sees its own sample catalog, never the user's project.
//! Writes are previews. Repeating a test always starts with identical data.

use apikit_core::{Environment, Project, Request, Row, Rule, Scenario, Vars, id};
use http_body_util::{BodyExt, Full, Limited, combinators::BoxBody};
use hyper::{
    Request as IncomingRequest, Response as OutgoingResponse,
    body::{Bytes, Incoming},
    server::conn::http1,
    service::service_fn,
};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use std::{convert::Infallible, sync::Arc, time::Duration};
use tokio::{net::TcpListener, runtime::Handle, sync::Semaphore, time::timeout};

mod contracts;
mod models;
mod visual;
pub use models::add_model_examples;

type Reply = OutgoingResponse<BoxBody<Bytes, Infallible>>;

pub const DEMO_ID: &str = "apikit-demo-shop";
pub const DEMO_ENV_ID: &str = "apikit-demo-loopback";
const CATALOG: &str = "商品目录";
const ORDERS: &str = "订单管理";
const PRICING: &str = "报价流程";

fn item(number: u64, english: bool) -> Option<Value> {
    let (sku, name, en, price, stock) = match number {
        42 => ("A17", "雾蓝方格笔记本", "Mist Blue Grid Notebook", 1990, 12),
        43 => ("B12", "浅灰帆布笔袋", "Grey Canvas Pencil Case", 2590, 8),
        _ => return None,
    };
    Some(json!({
        "id": number,
        "sku": sku,
        "name": if english { en } else { name },
        "priceCents": price,
        "currency": "CNY",
        "stock": stock,
        "available": stock > 0
    }))
}

fn rule(source: &str, path: &str, op: &str, expected: &str) -> Rule {
    Rule {
        source: source.into(),
        path: path.into(),
        op: op.into(),
        expected: expected.into(),
        ..Rule::default()
    }
}

fn capture(path: &str, name: &str) -> Rule {
    Rule {
        capture: name.into(),
        ..rule("json", path, "capture", "")
    }
}

fn request(
    folder: &str,
    name: &str,
    method: &str,
    path: &str,
    description: &str,
    body: &str,
) -> Request {
    let mut req = Request::new();
    req.folder = folder.into();
    req.name = name.into();
    req.method = method.into();
    req.url = format!("{{{{baseUrl}}}}{path}");
    req.description = description.into();
    req.headers.push(Row::new("Accept", "application/json"));
    if !body.is_empty() {
        req.body_kind = "json".into();
        req.body = body.into();
    }
    req
}

const SHOP_GUIDE: &str = r"# 商店接入指南

选择 **本地测试** 环境即可使用，全程无需联网。

## 读取商品

1. 打开「接口管理」里的「商品目录 → 商品详情」。
2. 发送请求，核对状态码和价格断言。
3. 将查询参数 `lang` 改成 `en`，再次发送即可看到英文商品名。

## 验证报价

在「自动化测试」中打开「报价校验」。场景会按 SKU 查询商品，提取编号，再用单价与数量核对报价。价格以分为单位。

| SKU | 件数 | 应付金额 |
| --- | --- | --- |
| A17 | 2 | 3980 |
| B12 | 3 | 7770 |

切换到「测试数据」可绑定「商品报价样本」，一次运行两组数据。

## 分支与循环

打开「订单管理 → 创建订单 → 设计」，检查下单参数和订单预览，再校验示例。尝试把示例里的 qty 改成字符串，查看类型提示。发送只会试算金额。

在「自动化测试 → 分支与循环」查看流程图。第一行数据创建预览，第二行查询订单。分支各跑两轮，未选中的步骤会在报告中标为跳过。

## 测试套件

打开「自动化测试 → 测试套件 → 商店回归」，按顺序运行报价校验和单价复查。单价复查会遍历两种商品，只有数量为 3 的一行才重复查询单价。报告中可核对条件跳过和每次请求。";

/// Initial data only. On subsequent launches, update the existing baseUrl in
/// the bundled environment rather than rebuilding the user's project.
pub fn project(base: &str) -> Project {
    let mut detail = request(
        CATALOG,
        "商品详情",
        "GET",
        "/items/42?lang=zh&stock=1",
        "查询示例商品。将 lang 改为 en 可切换英文名称，将 stock 设为 0 可隐藏库存。",
        "",
    );
    detail.example = format!("{:#}", item(42, false).unwrap());
    detail.schema = json!({"$ref":"#/components/schemas/商品"}).to_string();
    detail.rules = vec![
        rule("status", "", "eq", "200"),
        rule("json", "$.priceCents", "gt", "0"),
    ];

    let mut list = request(
        CATALOG,
        "查询商品列表",
        "GET",
        "/items?sku={{sku}}",
        "按 SKU 筛选商品，将首个商品的编号传给下一步。支持 A17、B12，留空返回全部。",
        "",
    );
    list.rules = vec![
        rule("status", "", "eq", "200"),
        capture("$.items[0].id", "itemId"),
    ];

    let inventory = request(
        CATALOG,
        "更新库存",
        "PUT",
        "/items/42/stock",
        "模拟修改库存。输入 0 至 10000 的整数，结果仅用于本次预览。",
        "{\n  \"stock\": 18\n}",
    );
    let mut create = request(
        ORDERS,
        "创建订单",
        "POST",
        "/orders",
        "按商品编号和数量试算订单，返回示例订单号，不扣减库存。",
        "{\n  \"itemId\": 42,\n  \"qty\": 2\n}",
    );
    contracts::bind(&mut create);
    let order = request(
        ORDERS,
        "查询订单",
        "GET",
        "/orders/1001",
        "查询一份固定的示例订单。",
        "",
    );
    let delete = request(
        ORDERS,
        "取消订单",
        "DELETE",
        "/orders/1001",
        "预览取消结果，不修改示例订单。",
        "",
    );

    let mut price = request(
        PRICING,
        "查询商品单价",
        "GET",
        "/items/{{itemId}}",
        "使用列表返回的商品编号查询 SKU 和单价，按分计价。",
        "",
    );
    price.rules = vec![
        rule("json", "$.sku", "eq", "{{sku}}"),
        rule("json", "$.priceCents", "gt", "0"),
        capture("$.priceCents", "unitPrice"),
    ];
    let mut quote = request(
        PRICING,
        "计算报价",
        "POST",
        "/quotes",
        "根据商品、单价和数量计算总价。修改测试数据的 expectedTotal 可体验失败定位。",
        r#"{
  "itemId": "{{itemId}}",
  "unitPrice": "{{unitPrice}}",
  "qty": "{{qty}}"
}"#,
    );
    quote.rules = vec![
        rule("status", "", "eq", "200"),
        rule("json", "$.totalCents", "eq", "{{expectedTotal}}"),
    ];

    let scenario = Scenario {
        id: id(),
        name: "报价校验".into(),
        steps: vec![list.id.clone(), price.id.clone(), quote.id.clone()],
        data: vec![Vars::from([
            ("sku".into(), "A17".into()),
            ("qty".into(), "2".into()),
            ("expectedTotal".into(), "3980".into()),
        ])],
        ..Default::default()
    };
    let recheck = Scenario {
        id: id(),
        name: "单价复查".into(),
        steps: vec![list.id.clone(), price.id.clone()],
        options: vec![
            apikit_core::StepOptions::default(),
            apikit_core::StepOptions {
                op: "eq".into(),
                variable: "qty".into(),
                expected: "3".into(),
                repeat: 2,
                delay_ms: 100,
                ..Default::default()
            },
        ],
        data: vec![
            Vars::from([("sku".into(), "A17".into()), ("qty".into(), "2".into())]),
            Vars::from([("sku".into(), "B12".into()), ("qty".into(), "3".into())]),
        ],
        ..Default::default()
    };
    let env = Environment {
        id: DEMO_ENV_ID.into(),
        name: "本地测试".into(),
        vars: vec![
            Row::new("baseUrl", base),
            Row::new("sku", "A17"),
            Row::new("itemId", "42"),
            Row::new("unitPrice", "1990"),
            Row::new("qty", "2"),
            Row::new("expectedTotal", "3980"),
        ],
    };
    let branch = contracts::scene(&list, &create, &order, &price);
    let mut project = Project {
        id: DEMO_ID.into(),
        name: "示例商店".into(),
        description: "用本机商品、订单与报价接口练习调试和数据驱动测试".into(),
        documents: vec![apikit_core::ProjectDoc {
            id: "demo-guide".into(),
            name: "商店接入指南".into(),
            body: SHOP_GUIDE.into(),
            ..Default::default()
        }],
        models: [(
            "商品".into(),
            json!({
                "type":"object","required":["id","sku","priceCents"],
                "properties":{
                    "id":{"type":"integer","description":"商品编号"},
                    "sku":{"type":"string","description":"库存编码"},
                    "name":{"type":"string","description":"本地化商品名称"},
                    "priceCents":{"type":"integer","description":"单价，单位为分"},
                    "currency":{"type":"string"},
                    "available":{"type":"boolean"}
                }
            }),
        )]
        .into(),
        datasets: vec![apikit_core::Dataset {
            id: "demo-prices".into(),
            name: "商品报价样本".into(),
            rows: vec![
                scenario.data[0].clone(),
                Vars::from([
                    ("sku".into(), "B12".into()),
                    ("qty".into(), "3".into()),
                    ("expectedTotal".into(), "7770".into()),
                ]),
            ],
        }],
        folders: vec![CATALOG.into(), ORDERS.into(), PRICING.into()],
        requests: vec![detail, list, inventory, create, order, delete, price, quote],
        active_env: env.id.clone(),
        environments: vec![env],
        suites: vec![apikit_core::Suite {
            id: id(),
            name: "商店回归".into(),
            scene_ids: vec![scenario.id.clone(), recheck.id.clone()],
            stop_on_fail: true,
        }],
        scenarios: vec![scenario, recheck, branch],
        ..Project::default()
    };
    contracts::models(&mut project);
    add_model_examples(&mut project);
    project
}

// Allow the request body editor to use either JSON numbers or quoted templates.
fn number(value: &Value) -> Option<u64> {
    value.as_u64().or_else(|| value.as_str()?.parse().ok())
}

fn route(method: &str, path: &str, query: &str, body: &Value) -> (u16, Value) {
    let param = |key: &str| {
        url::form_urlencoded::parse(query.as_bytes())
            .find(|(k, _)| k == key)
            .map(|(_, v)| v)
    };
    let en = param("lang").as_deref() == Some("en");
    match (method, path) {
        ("GET", "/items") => {
            let sku = param("sku").unwrap_or_default();
            let items: Vec<_> = [42, 43]
                .into_iter()
                .filter_map(|id| item(id, en))
                .filter(|p| sku.is_empty() || p["sku"] == sku.as_ref())
                .collect();
            (200, json!({ "items": items, "total": items.len() }))
        }
        ("GET", path) if path.starts_with("/items/") => {
            let Some(mut product) = path[7..].parse().ok().and_then(|n| item(n, en)) else {
                return (404, json!({"error": "找不到示例商品"}));
            };
            if param("stock").as_deref() == Some("0") {
                product.as_object_mut().unwrap().remove("stock");
            }
            (200, product)
        }
        ("PUT", "/items/42/stock") => match number(&body["stock"]) {
            Some(n @ 0..=10_000) => (200, json!({"id":42, "stock":n, "preview":true})),
            _ => (400, json!({"error":"stock 需要填写 0 至 10000 的整数"})),
        },
        ("POST", "/quotes" | "/orders") => {
            let Some(product) = number(&body["itemId"]).and_then(|n| item(n, false)) else {
                return (400, json!({"error":"itemId 需要填写 42 或 43"}));
            };
            let Some(qty @ 1..=100) = number(&body["qty"]) else {
                return (400, json!({"error":"qty 需要填写 1 至 100 的整数"}));
            };
            let unit = product["priceCents"].as_u64().unwrap();
            if path == "/quotes" && number(&body["unitPrice"]) != Some(unit) {
                return (422, json!({"error":"报价单价与商品单价不符"}));
            }
            let mut output = json!({"itemId": product["id"], "qty": qty, "unitPrice": unit, "totalCents": unit * qty, "currency":"CNY"});
            if path == "/orders" {
                output["orderId"] = json!(1001);
                output["preview"] = json!(true);
                (201, output)
            } else {
                (200, output)
            }
        }
        ("GET", "/orders/1001") => (
            200,
            json!({"orderId":1001,"itemId":42,"qty":2,"totalCents":3980,"status":"待发货"}),
        ),
        ("DELETE", "/orders/1001") => (
            200,
            json!({"orderId":1001,"status":"已取消","preview":true}),
        ),
        _ => (404, json!({"error":"此地址未定义示例接口"})),
    }
}

fn reply(status: u16, payload: Value) -> Reply {
    OutgoingResponse::builder()
        .status(status)
        .header("Content-Type", "application/json; charset=utf-8")
        .header("Cache-Control", "no-store")
        .header("X-ApiKit-Demo", "shop")
        .body(Full::new(Bytes::from(payload.to_string())).boxed())
        .expect("static response headers")
}

async fn handle(req: IncomingRequest<Incoming>, host: &str) -> Result<Reply, Infallible> {
    let (parts, body) = req.into_parts();
    if parts.headers.get("host").and_then(|h| h.to_str().ok()) != Some(host) {
        return Ok(reply(400, json!({"error":"请使用示例服务的本机地址"})));
    }
    let Ok(data) = Limited::new(body, 64 * 1024).collect().await else {
        return Ok(reply(413, json!({"error":"示例请求过大或不完整"})));
    };
    if let Some(response) = visual::serve(parts.method.as_str(), parts.uri.path()) {
        return Ok(response);
    }
    let body = serde_json::from_slice(&data.to_bytes()).unwrap_or(Value::Null);
    if parts.method == hyper::Method::POST
        && let Some(protocol) = models::Protocol::for_path(parts.uri.path())
    {
        return Ok(protocol.serve(&body).await);
    }
    let (status, value) = route(
        parts.method.as_str(),
        parts.uri.path(),
        parts.uri.query().unwrap_or_default(),
        &body,
    );
    Ok(reply(status, value))
}

/// Bind an ephemeral loopback port synchronously; return only after it is ready.
/// Dropping the desktop runtime shuts down this listener and its connections.
pub fn start(rt: &Handle) -> Result<String, String> {
    let socket = std::net::TcpListener::bind(("127.0.0.1", 0)).map_err(|e| e.to_string())?;
    let host = socket.local_addr().map_err(|e| e.to_string())?.to_string();
    socket.set_nonblocking(true).map_err(|e| e.to_string())?;
    let _entered = rt.enter();
    let listener = TcpListener::from_std(socket).map_err(|e| e.to_string())?;
    let base = format!("http://{host}");
    rt.spawn(async move {
        let slots = Arc::new(Semaphore::new(12));
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                tokio::time::sleep(Duration::from_millis(200)).await;
                continue;
            };
            let Ok(slot) = slots.clone().try_acquire_owned() else {
                continue;
            };
            let host = host.clone();
            tokio::spawn(async move {
                let _slot = slot;
                let service = service_fn(|req| handle(req, &host));
                let conn = http1::Builder::new()
                    .keep_alive(false)
                    .serve_connection(TokioIo::new(stream), service);
                let _ = timeout(Duration::from_secs(5), conn).await;
            });
        }
    });
    Ok(base)
}

#[cfg(test)]
mod tests {
    use super::*;
    use apikit_core::{http, runner};
    use tokio_util::sync::CancellationToken;

    #[test]
    fn query_fields_are_live_and_mutations_do_not_change_the_fixture() {
        let (status, item) = route("GET", "/items/42", "stock=0&lang=en", &Value::Null);
        assert_eq!(status, 200);
        assert_eq!(item["name"], "Mist Blue Grid Notebook");
        assert!(item.get("stock").is_none());
        let (_, update) = route("PUT", "/items/42/stock", "", &json!({"stock": 96}));
        assert_eq!(update["stock"], 96);
        let (_, original) = route("GET", "/items/42", "", &Value::Null);
        assert_eq!(original["stock"], 12);
        assert_eq!(route("GET", "/items/999", "", &Value::Null).0, 404);
        assert_eq!(
            route("POST", "/orders", "", &json!({"itemId": 42, "qty": 0})).0,
            400
        );
    }

    #[tokio::test]
    async fn every_example_works_as_a_standalone_request() {
        let base = start(&Handle::current()).unwrap();
        assert!(base.starts_with("http://127.0.0.1:"));
        let p = project(&base);
        // Replay the paced streams concurrently while respecting the server's
        // connection limit. Each task still uses its own isolated cookie jar.
        let mut jobs = tokio::task::JoinSet::new();
        let slots = Arc::new(Semaphore::new(8));
        for req in &p.requests {
            let slots = slots.clone();
            let req = req.clone();
            let vars = p.values();
            let models = p.models.clone();
            jobs.spawn(async move {
                let _slot = slots.acquire().await.unwrap();
                let result =
                    http::execute_with_models(&req, &vars, CancellationToken::new(), &models).await;
                (req, result)
            });
        }
        for (req, result) in jobs.join_all().await {
            assert!(result.error.is_empty(), "{}: {}", req.name, result.error);
            assert!(
                (200..300).contains(&result.status),
                "{}: {}",
                req.name,
                result.body
            );
            assert!(
                result.checks.iter().all(|c| c.passed),
                "{}: {:?}",
                req.name,
                result.checks
            );
            if !req.example.is_empty() {
                assert_eq!(
                    serde_json::from_str::<Value>(&req.example).unwrap(),
                    serde_json::from_str::<Value>(&result.body).unwrap()
                );
            }
            if let Some(id) = req.id.strip_prefix(visual::ID_PREFIX) {
                visual::verify(id, &result);
            } else if req.id.starts_with(models::ID_PREFIX) {
                let output = result.llm.unwrap();
                assert!(output.complete && output.error.is_empty(), "{}", req.name);
                assert_eq!(output.streaming, output.first_token_ms.is_some());
            } else {
                assert!(result.llm.is_none());
            }
        }
    }

    #[tokio::test]
    async fn captures_flow_between_steps_and_failed_rows_stay_isolated() {
        let p = project(&start(&Handle::current()).unwrap());
        let mut s = p.scenarios[0].clone();
        let success = runner::run(&p, &s, &Vars::new(), CancellationToken::new()).await;
        assert!(success.passed, "{:?}", success.steps);
        let mut missing = s.data[0].clone();
        missing.insert("sku".into(), "absent".into());
        let second = Vars::from([
            ("sku".into(), "B12".into()),
            ("qty".into(), "3".into()),
            ("expectedTotal".into(), "7770".into()),
        ]);
        s.data[0].insert("expectedTotal".into(), "4180".into());
        s.data.extend([missing, second]);
        let report = runner::run(&p, &s, &Vars::new(), CancellationToken::new()).await;
        assert!(!report.passed);
        let states: Vec<_> = report
            .steps
            .iter()
            .map(|step| step.state.as_str())
            .collect();
        assert_eq!(
            states,
            [
                "pass", "pass", "fail", "fail", "skip", "skip", "pass", "pass", "pass"
            ]
        );
    }
}
