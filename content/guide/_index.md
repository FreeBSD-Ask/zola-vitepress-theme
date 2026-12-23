+++
title = "指南"
description = "主题的安装、配置、部署、GitBook 迁移与升级流程。"
sort_by = "weight"
[extra]
nav_key = "guide/_index"
edit_path = "guide/_index.md"
+++

# 指南

这一部分面向主题使用者：从安装到上线，按顺序读完即可独立维护一个文档站。

| 页面 | 内容 |
| ---- | ---- |
| [快速开始](@/guide/getting-started.md) | 环境要求、子模块安装（指定 `main`）、最小 `zola.toml`、本地预览与生产构建 |
| [站点配置](@/guide/configuration.md) | `[extra]` 全部选项：品牌、布局、导航、页脚、多语言、功能开关与安全约定 |
| [部署](@/guide/deployment.md) | 固定到提交 SHA 的可复用工作流 `deploy-pages.yml`、复合 Action、多书聚合工作流与发布流水线 |
| [从 GitBook 迁移](@/guide/gitbook.md) | `SUMMARY.md` 解析、链接与资源改写、多语言书与多书聚合 |
| [升级](@/guide/upgrade.md) | 版本与标签策略、`theme-ref`、子模块升级与检查清单 |

如果你更想先看效果，直接跳到[能力演示](@/showcase/_index.md)：每一项能力都有对应的演示页面与可复制的配置。
