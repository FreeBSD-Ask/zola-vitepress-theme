+++
title = "性能"
description = "字体子集与预加载、按需加载的脚本、SRI、零运行时依赖，以及线上火焰图分析结果。"
date = 2026-12-22
weight = 6
[extra]
nav_key = "showcase/performance"
edit_path = "showcase/performance.md"
+++

# 性能

主题的目标是：首屏只加载当前页面真正需要的资源，所有交互脚本体积小、按需加载，并且不依赖任何构建期或运行期的 Node 工具链。

<!-- more -->

## 资源结构

| 资源 | 体积 | 加载策略 |
| ---- | ---- | ---- |
| `css/fonts.css` | 约 462 KB（536 条 `@font-face`、259 个中文子集声明） | 渲染阻塞样式表；`unicode-range` 让浏览器只下载页面用到的子集 |
| `main.css` | 由 Zola 编译 Sass，随站点内容变化 | 渲染阻塞；带 SRI |
| `js/theme.js` | 约 68 KB（未压缩） | `defer`；外观、抽屉、导航溢出、大纲滚动、复制按钮与表格渐隐 |
| `js/medium-zoom.min.js` | 约 9.5 KB | `defer`；仅当 `lightbox = true` |
| `js/search.js` | 约 30 KB | `defer`；Pagefind 运行时在悬停或聚焦搜索框时预取 |
| `js/mathjax/` | 约 12 MB 目录 | 只有正文检测到公式分隔符的页面才加载 `tex-svg.js` |
| 三个 JS 合计 | 约 107 KB（gzip 约 33 KB） | 均为 `defer`，Pagefind 本体在首次搜索时才加载 |
| 字体子集 | 259 个中文 + 243 个等宽 + 16 个 Inter（共 518 个 woff2） | 每页只预加载 `font_preload` 的 5 个首屏子集，其余按需 |

所有本地 CSS/JS 通过 `get_hash()` 输出 SRI（sha384）与 `crossorigin`，并用 `cachebust=true` 生成内容哈希查询参数；字体、MathJax 与 Pagefind 运行时都在仓库内，不请求第三方 CDN。Google Analytics 默认关闭，只有配置 `analytics_google` 才会加载。

## 字体

`font_preload` 默认预加载 5 个首屏子集：`0`（ASCII/拉丁）、`3`、`26`、`4`（高频汉字块）与 `256`（全角标点，含标题里的全角问号）。`crossorigin="anonymous"` 让预加载与后续 `@font-face` 请求命中同一缓存，不会重复下载。首屏字体内嵌（`critical_font`）已经下线：实测浏览器按整篇文档的文本触发字体加载，内联首屏子集省不下任何分片请求，只会让每个页面的 HTML 多出约 74 KB。

## 脚本

- 导航溢出测量在 `requestAnimationFrame` 中合并执行，窗口尺寸变化时才重新计算；滚动监听全部是 `passive: true`。
- 目录滚动高亮只在滚动时读取必要的位置，并在 `resize` / `load` 时失效缓存。
- 搜索索引缺失时只显示提示，不会初始化 Pagefind；搜索弹窗的 DOM 在页面加载时已存在，但 Pagefind 模块与索引片段在首次需要时才请求。
- 主题不包含任何打包器运行时、水合框架或客户端路由；页面是完整的静态 HTML，交互由原生 ES2020 完成。

## 零运行时依赖

仓库没有 Node.js、Bun 或 Python 脚本：资源生成、fixture 验收、产物审计、浏览器验收、GitBook 导入与多书聚合都是 `tools/` 下的 Rust 二进制。主题使用者与转换器生成的站点同样零依赖：生成物自带 POSIX `build.sh`，只调用 `zola` 与 `pagefind_extended`。

`cargo run -p xtask -- guard --check` 会拦住任何 Node/Bun/Python 回潮，并校验工作流、脚本清单与生成资源哈希。

## 实测与火焰图

对实际部署站点（`https://docs.bsdcn.org/zola-vitepress-theme/`）的全量页面测试、冷加载 CPU 采样与火焰图分析结果见仓库的 [运行时性能报告](https://github.com/FreeBSD-Ask/zola-vitepress-theme/blob/main/docs/performance/runtime-2026-12-22.md)。报告记录了核心 Web 指标、资源体积、主线程热点与已实施的优化。
