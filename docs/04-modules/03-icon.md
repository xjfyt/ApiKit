# ApiKit 图标

> **对应代码**
> - `assets/ApiKit.png` — 透明底母版
> - `src/view.rs` — 系统窗口图标解码
> - `src/main.rs` — 原生应用图标入口
>
> **维护提示** — 符号、底色或平台使用尺寸改变时同步三种资源与界面示例。
> **最后验证** — 2026-12-31

## 一、用途与尺寸

<img src="../../assets/ApiKit.png" width="180" alt="深蓝渐变底上的两个白色互锁接口">

[透明底原图](../../assets/ApiKit.png) · [Dock 与示例用图](../../assets/icon-384.png) · [系统窗口用图](../../assets/toolbar.png)

两段白色连接环象征客户端与服务端对接。底色从左上角的亮蓝过渡到右下角的深钴蓝，交叠处用浅色阴影区分前后。母版为 1254 × 1254 的透明 PNG，由两张候选图合成。macOS Dock 与本机示例图使用 384 × 384 的版本。系统窗口图标使用 128 × 128 的版本。工作台标题栏只显示主窗口入口与当前项目，不重复展示产品图标和名称。运行时只读本地资源。

## 二、合成提示词

```text
Use case: logo-brand. Precise two-reference edit for ONE finished transparent native Mac application icon. Use image 1 solely for the base tile. Preserve its exact bright sky azure upper-left to rich saturated royal cobalt blue lower-right gradient, smooth superellipse silhouette, face-on square proportions, corner radii and size. Remove the white double arrows and circular port symbols entirely. Use image 2 solely for the center symbol. Trace the two interlocking diagonal open rounded links from reference 2 with their exact geometric silhouette and spacing, same lower-left to upper-right angle, but make BOTH broad links bright matte porcelain WHITE. The two white interlocking link shapes must remain individually legible with a precise narrow blue negative-space separation at crossings, subtle white-on-white folded faces with a little cool pale blue occlusion shading to describe the folds. Not cyan and purple. Do not use reference 2's navy background. Crisp and exceptionally simple. The white symbol centered and about 66 percent the width of the blue tile. Keep all transparent margin clean with absolutely no artifacts. Tile fills 90% of square artboard, equal transparent margins. No outlines, no letters or text, no arrows, no dots, no extra graphic, no glass, no glow, no heavy gloss, no perspective, no background under the blue icon tile. One icon only.
```
