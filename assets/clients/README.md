# 客户端图标

程序编译时内嵌 PNG，在本地显示客户端名称。图标用于标识编程语言或开发工具，名称与商标归各自的权利人所有，与 ApiKit 无赞助或背书关系。

资源来自 [Devicon v2.17.0](https://github.com/devicons/devicon/tree/v2.17.0/icons)，遵循 [MIT 许可](LICENSE)。各 PNG 文件名与上游 `icons/<名称>/<名称>-original.svg` 对应，使用 resvg 和 Sharp 将矢量原图缩放为透明背景的 48 × 48 RGBA 图。为适配深色主题，`rust-dark.png` 采用浅色单色图案，`java-dark.png` 提高了蓝色与红色的亮度。

Shell 和 HTTP 沿用 ApiKit 自带的终端和地球图标。
