# ApiKit 协作约定

> **维护提示** — 开发验证入口或提交规范变更时更新。
> **最后验证** — 2026-12-31

## 一、工作区

修改前查看当前分支与未提交改动，保留用户工作。运行和调试使用隔离的 `APIKIT_HOME` 和合成项目。保持项目可独立构建，禁止引入指向其他工作树的路径依赖。日常验证不使用真实接口、密钥或用户的本地数据库。

## 二、文档

按[文档中心](./docs/README.md)找到维护入口，遵循[文档编写规范](./docs/00-doc-rules.md)。行为变更同步编号页及对应测试。修改命令行、MCP 或 Skill 时核对[公共入口](./docs/01-overview/02-public-api-catalog.md)和[登记清单](./scripts/public-api-docs-manifest.json)。

## 三、验证与提交

按[开发验证](./docs/05-maintenance/01-validation.md)执行适用的测试，运行 `npm run docs:check:strict`，以改动前的提交为基准运行 `node scripts/check-public-api-docs.mjs --base <base>`。明确区分真机、离屏和未覆盖的环境。

遵循[文档规范](./docs/00-doc-rules.md)第八节。标题使用 `type(scope): 中文摘要`，正文按顺序写原因、事项、关联、改动和验证，标明实际协作者。按可复核的修改点拆分，同一事项沿用相同名称。每笔包含相应测试，排除本机日志、构建产物和临时检查结果。
