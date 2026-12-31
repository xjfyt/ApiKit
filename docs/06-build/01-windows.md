# Windows 开发与验收

> **对应代码**
> - `Cargo.toml` — 桌面端依赖和编译选项
> - `src/native.rs` — 窗口行为和平台适配
> - `src/main.rs` — 原生窗口事件与输入
> - `.github/workflows/ci.yml` — 工作区测试和工具链版本
>
> **维护提示** — Rust 工具链、Windows 依赖、窗口交互或持续集成矩阵变化时更新
> **最后验证** — 2026-12-31（核对构建配置和源码，实机项目按下方清单验收）

## 一、构建与启动

在 x64 Windows 上安装 Rust 的 MSVC 工具链和 Visual Studio Build Tools 的「使用 C++ 的桌面开发」工作负载，包含 MSVC 编译器及 Windows SDK。从仓库根目录打开 PowerShell，使用与 [桌面 CI](../../.github/workflows/ci.yml) 相同的工具链。

```powershell
rustup toolchain install 1.97.1-x86_64-pc-windows-msvc --profile minimal --component rustfmt
cargo +1.97.1-x86_64-pc-windows-msvc test --workspace --locked
cargo +1.97.1-x86_64-pc-windows-msvc run --locked --release
```

首次编译需要下载 Cargo 依赖。SQLite 随 Rust 项目编译。预览时可在启动前设置 `$env:APIKIT_HOME` 为单独的本地测试目录，隔离个人项目与测试数据。

## 二、与 macOS 对照

两端共享 [CPUI 布局与绘制](../04-modules/01-cpui.md)。Windows 的窗口按钮位于右上角，macOS 保留系统红绿灯。对照界面时先固定窗口逻辑尺寸，建议从 1350 × 820 缩到 980 × 660，比较请求和响应的可用空间、控件间距和文字裁切。

| 项目 | 在 Windows 上的验收操作 |
| --- | --- |
| 玻璃与字体 | 切换玻璃效果，核对工具栏反光、选中行和输入框的文字对比度。检查中英文、表情与 JSON 的基线。 |
| 缩放与命中 | 在 100%、125%、150%、200% 下拖动窗口边缘和分隔条，展开或收起目录。跨屏后拖动标签重新排序，用右键打开 JSON 字段菜单，核对选中项、弹出菜单和光标位置。 |
| 窗口行为 | 拖动标题区，依次验证最小化、最大化、还原及关闭。确认在边缘内侧仍能点击按钮。 |
| 输入 | 用中文输入法编辑表格和正文，确认候选词时不发送请求。检查选择、粘贴及撤销。按 `Ctrl + K` 搜索接口，确认输入法选词时不会误打开搜索结果。 |
| 本地请求与测试 | 在独立测试目录中打开「示例商店」，发送「商品详情」请求，运行「报价校验」场景并查看报告。重启后确认历史可见，再次发送时应使用本次启动的回环地址。 |

[桌面 CI](../../.github/workflows/ci.yml) 在 Windows 和 macOS 原生环境执行工作区测试。跨目标 `cargo check` 只覆盖编译期检查，窗口呈现、输入法和高 DPI 交互需要另做实机验收。
