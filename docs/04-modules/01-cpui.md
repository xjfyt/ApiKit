# ApiKit 的本地 CPUI

> **对应代码**
> - `crates/folio-cpui/` — 控件、布局、交互命中和虚拟滚动
> - `crates/folio-render/` — 字体、光栅化和平台呈现
> - `crates/folio-theme/` — 调色板和主题清单
> - `crates/folio-emoji/` — 表情序列识别
> - `src/view.rs` — 桌面工作台的布局与绘制入口
>
> **维护提示** — 本地库边界、窗口特性、绘制后端或测试入口变化时更新
> **最后验证** — 2026-12-31

## 一、库和依赖

ApiKit 将四个 Rust 库、主题和测试夹具一起保存在本仓库。检出本仓库即可构建，不需要额外工作树、Git 子模块、全局字体包或本地路径配置。与外部库一样，首次构建仍需从 Cargo 注册表获取依赖。

| 本地包 | 责任边界 |
| --- | --- |
| [folio-cpui](../../crates/folio-cpui/src/lib.rs) | 描述树、Taffy 布局、交互命中、控件、虚拟滚动及像素缓存 |
| [folio-render](../../crates/folio-render/src/lib.rs) | 字体解析、字形整形、CPU 光栅化、图层与显示缓冲 |
| [folio-theme](../../crates/folio-theme/src/lib.rs) | 调色板、控件状态与主题清单校验 |
| [folio-emoji](../../crates/folio-emoji/src/lib.rs) | emoji 序列识别 |

## 二、窗口、材质与重绘

坐标统一使用逻辑像素。macOS 通过 IOSurface 呈现，Windows 通过 softbuffer 呈现。两个平台使用相同的布局、渐变、圆角和描边原语。字体回退和系统窗口呈现存在平台差异，因此比较界面时应固定逻辑尺寸及缩放，分别核对中文、英文和混合文本的基线与裁切。

桌面目标需要显式启用 `folio-render` 的 `window` 特性。离屏测试可直接创建 `Renderer::offscreen`，不需要启动窗口。输入法、焦点、选区和业务状态由宿主管理。新控件应让绘制和命中使用同一帧的几何，尤其注意滚动、浮层与高 DPI 坐标转换。

开发构建保留字形、合成及布局热点的优化，以减少调试版逐像素重绘成本。长列表优先使用 `ScrollViewport` 和 `VisibleWindow`。复用 `SurfaceCache` 时，字号、缩放、颜色、几何或数据有变化都应使相应缓存失效。控件静止后无需持续申请下一帧。

## 三、验证

从仓库根目录运行前两条命令可测试四个库，并用离屏示例验证交互命中与虚拟列表。最后一条命令需要安装 `x86_64-pc-windows-msvc` 目标，用于检查 Windows 平台分支。窗口控件、输入法、字体和 DPI 切换按 [Windows 验收清单](../06-build/01-windows.md) 在实机核对。

```sh
cargo test --locked -p folio-cpui -p folio-render -p folio-emoji -p folio-theme --no-default-features
cargo run --locked -p folio-cpui --example offscreen_demo
cargo check --locked --target x86_64-pc-windows-msvc -p folio-render --features window
```

## 四、来源与更新

初次引入基线为 [Folio 6537c376](https://github.com/xjfyt/Folio/tree/6537c3761924a0daec9167e20fc933432b8efe9e)。四个包名保留上游命名以方便对比。主题测试引用的 [schema](../../crates/folio-theme/testdata/theme-v1.schema.json) 已随包存放。此后修改在 ApiKit 内独立维护，不在构建时拉取上游代码。

导入新版本时需比较四个包的公开 API、主题资源、测试夹具和 Cargo 特性，保留 ApiKit 已完成的适配，再运行上述验证。项目许可和上游声明见 [LICENSE](../../LICENSE)、[NOTICE](../../NOTICE)，测试字库和衍生主题同时保留各自的许可文件。
