use super::*;

const SURFACE: Color = Color::hex(0xf6f7fc);

fn act(a: Action) -> A {
    A::Protocol(a)
}

fn input(u: &mut Ui, b: Rect, key: Field, value: &str, hint: &str) {
    let multi = matches!(key, Field::Document | Field::Variables | Field::Arguments);
    u.fill(b, if multi { WHITE.alpha(0.86) } else { SURFACE }, 10.);
    u.border(b, if u.hover(b) { ACCENT.alpha(0.38) } else { LINE }, 10.);
    u.input(
        b.inset(2., 2.),
        F::Protocol(key),
        value,
        hint,
        multi,
        key == Field::Session,
    );
}

fn modes(u: &mut Ui, area: Rect, mcp: bool) {
    let tabs = r(area.x, area.y, 214., 34.);
    u.fill(tabs, LINE.alpha(0.64), 12.);
    let on = u.slide(
        "protocol-mode",
        r(
            if mcp { 116. } else { 3. },
            3.,
            if mcp { 95. } else { 113. },
            28.,
        ),
    );
    u.glass(r(area.x + on.x, area.y + on.y, on.w, on.h), 10.);
    for (is_mcp, label, icon, x, width) in [
        (false, "GraphQL", "graphql", 3., 113.),
        (true, "MCP", "mcp", 116., 95.),
    ] {
        let b = r(area.x + x, area.y + 3., width, 28.);
        let active = is_mcp == mcp;
        let tint = if active || u.hover(b) { ACCENT } else { MUTED };
        u.icon(r(b.x + 14., b.y + 6., 16., 16.), icon, tint);
        u.text(r(b.x + 36., b.y, b.w - 38., b.h), label, 13., tint, active);
        u.hit(b, A::OpenProtocol(is_mcp));
    }
    u.text(
        r(tabs.right() + 15., area.y, area.w - tabs.w - 55., 34.),
        if mcp {
            "Streamable HTTP   /   JSON-RPC 2.0"
        } else {
            "GraphQL over HTTP"
        },
        12.5,
        MUTED,
        false,
    );
    u.tool(
        r(area.right() - 32., area.y + 1., 32., 32.),
        "close",
        act(Action::Close),
        "返回工作台，保留当前项目的输入",
    );
}

fn endpoint(u: &mut Ui, b: Rect, c: &Composer) {
    let address = r(b.x, b.y, b.w - 126., b.h);
    u.fill(address, SURFACE, 12.);
    u.border(address, LINE, 12.);
    let post = r(b.x + 5., b.y + 5., 57., b.h - 10.);
    let tint = method_color("POST");
    u.fill(post, tint.alpha(0.1), 8.);
    u.center(post, "POST", 13., tint, true);
    let (url, placeholder) = if c.mcp {
        (&c.rpc.endpoint, "https://example.com/mcp")
    } else {
        (&c.graphql.endpoint, "https://example.com/graphql")
    };
    u.input(
        r(post.right() + 4., b.y + 3., address.w - 69., b.h - 6.),
        F::Protocol(Field::Endpoint),
        url,
        placeholder,
        false,
        false,
    );
    u.button(
        r(address.right() + 12., b.y, 114., b.h),
        "生成请求",
        "api",
        true,
        act(Action::Build),
    );
}

fn json_input(u: &mut Ui, b: Rect, title: &str, key: Field, text: &str) {
    u.text(r(b.x, b.y, b.w - 110., 32.), title, 13., INK, true);
    let format = r(b.right() - 102., b.y + 2., 102., 28.);
    if u.hover(format) {
        u.fill(format, PALE, 9.);
    }
    u.center(format, "格式化 JSON", 12., ACCENT, true);
    u.hit(format, act(Action::Format));
    input(u, r(b.x, b.y + 38., b.w, b.h - 38.), key, text, "{}");
}

fn graphql(u: &mut Ui, b: Rect, g: &GraphQl) {
    let left = r(b.x, b.y, (b.w * 0.58).floor() - 8., b.h);
    let right = r(left.right() + 16., b.y, b.right() - left.right() - 16., b.h);
    u.text(
        r(left.x, left.y, left.w, 32.),
        "查询文档  ·  Query / Mutation",
        13.,
        INK,
        true,
    );
    input(
        u,
        r(left.x, left.y + 38., left.w, left.h - 38.),
        Field::Document,
        &g.document,
        "输入 GraphQL 文档",
    );
    u.text(
        r(right.x, right.y, right.w, 32.),
        "操作名  ·  operationName",
        13.,
        INK,
        true,
    );
    input(
        u,
        r(right.x, right.y + 38., right.w, 35.),
        Field::Operation,
        &g.operation,
        "多操作文档需指定名称",
    );
    json_input(
        u,
        r(right.x, right.y + 87., right.w, right.h - 87.),
        "变量  ·  variables",
        Field::Variables,
        &g.variables,
    );
}

impl Method {
    fn label(self) -> &'static str {
        match self {
            Self::Initialize => "初始化",
            Self::Ready => "通知就绪",
            Self::Tools => "工具列表",
            Self::Call => "调用工具",
            Self::Resources => "资源列表",
            Self::Read => "读取资源",
            Self::Prompts => "提示词列表",
            Self::Get => "获取提示词",
        }
    }
}

fn methods(u: &mut Ui, b: Rect, current: Method) {
    u.fill(b, SURFACE, 14.);
    let top = b.y + 6.;
    let h = ((b.h - 12.) / Method::ALL.len() as f32).min(61.);
    let pill = u.slide(
        "rpc-method",
        r(0., h * current as usize as f32, b.w - 12., h - 2.),
    );
    let mark = r(b.x + 6., top + pill.y, pill.w, pill.h);
    u.glass(mark, 10.);
    u.border(mark, ACCENT.alpha(0.18), 10.);
    for (i, method) in Method::ALL.into_iter().enumerate() {
        let row = r(b.x + 6., top + i as f32 * h, b.w - 12., h - 2.);
        let active = current == method;
        if !active && u.hover(row) {
            u.fill(row, ACCENT.alpha(0.06), 10.);
        }
        let ink = if active { ACCENT } else { INK };
        let block = row.inset(11., 0.);
        let y = block.y + (block.h - 36.) * 0.5;
        u.text(
            r(block.x, y, block.w, 19.),
            method.label(),
            12.7,
            ink,
            active,
        );
        u.mono(
            r(block.x, y + 19., block.w, 17.),
            method.key(),
            11.2,
            MUTED,
            false,
        );
        u.hit(row, act(Action::Method(method)));
    }
}

fn rpc_fields(u: &mut Ui, area: Rect, rpc: &Rpc) {
    let b = area.inset(0., 1.);
    let method = rpc.method;
    let args = &rpc.params[method as usize];
    u.text(r(b.x, b.y, b.w - 166., 32.), method.label(), 16., INK, true);
    let version = r(b.right() - 164., b.y, 164., 32.);
    u.fill(version, SURFACE, 9.);
    u.border(version, LINE, 9.);
    u.text(
        r(version.x + 10., version.y, 32., 32.),
        "版本",
        12.,
        MUTED,
        false,
    );
    u.mono(
        r(version.x + 46., version.y, 92., 32.),
        rpc.version,
        12.,
        INK,
        true,
    );
    u.icon(
        r(version.right() - 24., version.y + 8., 16., 16.),
        "down",
        MUTED,
    );
    u.hit(
        version,
        A::Select(
            VERSIONS
                .into_iter()
                .map(|v| (v.into(), act(Action::Version(v))))
                .collect(),
        ),
    );
    if method == Method::Initialize {
        let group = r(b.x, b.y + 55., b.w, 116.);
        u.fill(group, SURFACE, 12.);
        let label = concat!("apikit  /  ", env!("CARGO_PKG_VERSION"));
        for (i, (key, value)) in [
            ("protocolVersion", rpc.version),
            ("clientInfo", label),
            ("capabilities", "{}"),
        ]
        .into_iter()
        .enumerate()
        {
            let y = group.y + 4. + i as f32 * 36.;
            u.mono(r(b.x + 14., y, 148., 36.), key, 12., MUTED, false);
            u.mono(r(b.x + 176., y, b.w - 192., 36.), value, 12., INK, true);
        }
        u.text(
            r(b.x, group.bottom() + 21., b.w, 23.),
            "会话流程",
            13.,
            INK,
            true,
        );
        for (i, line) in [
            "生成并发送初始化请求，核对响应中的协议版本。",
            "选择「通知就绪」，按需填入服务端返回的会话 ID。",
            "发送通知后，再选择列表、读取或调用操作。",
        ]
        .into_iter()
        .enumerate()
        {
            let y = group.bottom() + 55. + i as f32 * 34.;
            let mark = r(b.x, y, 21., 21.);
            u.fill(mark, PALE, 10.);
            u.center(mark, &(i + 1).to_string(), 12., ACCENT, true);
            u.text(r(b.x + 30., y, b.w - 30., mark.h), line, 12.5, MUTED, false);
        }
        return;
    }
    let title = r(b.x, b.y + 46., b.w, 24.);
    u.text(title, "会话 ID  ·  MCP-Session-Id", 13., MUTED, true);
    u.icon(r(b.right() - 19., title.y + 3., 16., 16.), "lock", MUTED);
    input(
        u,
        r(b.x, title.bottom() + 5., b.w, 35.),
        Field::Session,
        &rpc.session,
        "服务端分配时必填，支持私密变量",
    );
    let y = b.y + 124.;
    let (key, label, hint) = match method {
        Method::Call => (Field::Name, "工具名称", "填写 tools/list 返回的工具名"),
        Method::Get => (Field::Name, "提示词名称", "填写 prompts/list 返回的名称"),
        Method::Read => (Field::Name, "资源 URI", "填写 resources/list 返回的 URI"),
        Method::Ready => {
            u.fill(r(b.x, y, b.w, 68.), SURFACE, 12.);
            u.mono(
                r(b.x + 12., y + 5., b.w - 24., 27.),
                "notifications/initialized",
                13.,
                INK,
                true,
            );
            u.text(
                r(b.x + 12., y + 32., b.w - 24., 25.),
                "通知无请求 ID。接收成功时通常返回 202 和空正文。",
                12.,
                MUTED,
                false,
            );
            return;
        }
        Method::Tools | Method::Resources | Method::Prompts => (
            Field::Cursor,
            "翻页游标  ·  cursor",
            "首页留空，翻页时填入 nextCursor",
        ),
        Method::Initialize => return,
    };
    let value = if key == Field::Cursor {
        &args.cursor
    } else {
        &args.name
    };
    u.text(r(b.x, y, b.w, 24.), label, 13., MUTED, true);
    input(u, r(b.x, y + 29., b.w, 35.), key, value, hint);
    if matches!(method, Method::Call | Method::Get) {
        let y = y + 77.;
        json_input(
            u,
            r(b.x, y, b.w, b.bottom() - y),
            "参数  ·  arguments",
            Field::Arguments,
            &args.arguments,
        );
    }
}

pub fn draw(u: &mut Ui, area: Rect, w: &Work) {
    let c = &w.protocol;
    let inner = area.inset(18., 15.);
    modes(u, inner, c.mcp);
    u.line(area.x, inner.y + 47., area.w);
    endpoint(u, r(inner.x, inner.y + 62., inner.w, 39.), c);
    let body = r(inner.x, inner.y + 115., inner.w, inner.h - 149.);
    if c.mcp {
        let menu = r(body.x, body.y, 218., body.h);
        methods(u, menu, c.rpc.method);
        rpc_fields(
            u,
            r(menu.right() + 18., body.y, body.w - 236., body.h),
            &c.rpc,
        );
    } else {
        graphql(u, body, &c.graphql);
    }
    let note = match (c.mcp, c.rpc.method) {
        (true, Method::Call) => {
            "工具可能修改远端数据。请在生成草稿后检查目标、参数和鉴权，再手动发送。"
        }
        (true, _) => "每次生成一个 HTTP 草稿。按握手顺序手动发送，后续请求使用服务端协商的版本。",
        _ => "生成后可在 HTTP 调试页设置鉴权、添加断言或保存接口。此处不会发送请求。",
    };
    u.icon(r(body.x, body.bottom() + 16., 16., 16.), "info", MUTED);
    u.text(
        r(body.x + 23., body.bottom() + 12., body.w - 23., 24.),
        note,
        12.,
        MUTED,
        false,
    );
}
