+++
title = "能力演示"
description = "主题全部能力的可操作演示：版式、导航、内容组件、搜索、多语言、外观与无障碍、性能。"
sort_by = "weight"
[extra]
nav_key = "showcase/_index"
edit_path = "showcase/_index.md"
+++

# 能力演示

这一部分的每个页面都直接运行在本主题上：看到的效果就是主题的默认行为，页面里的配置片段可以原样复制到自己的 `zola.toml`。完整选项表见[站点配置](@/guide/configuration.md)。

## 能力清单

| 能力 | 演示位置 | 关键配置 |
| ---- | ---- | ---- |
| 首页 hero 与特性网格 | 本站[首页](@/_index.md) | 根 section 的 `[extra] layout = "home"`、`hero`、`features` |
| 顶栏下拉、`activeMatch`、`⋯` 溢出菜单 | 本站顶栏与[版式与导航](@/showcase/layout.md) | `nav[].items`、`activeMatch`、`texts` |
| 顶栏第二行分类条 | 本站顶栏第二行 | `section_nav` |
| 左侧目录、分组折叠、链接分组、外部条目 | [侧栏与 toc.json](@/reference/toc.md) | `toc.json` |
| 面包屑、翻页、编辑链接、更新时间、站点页脚 | 每个文档页底部与[版式与导航](@/showcase/layout.md) | `edit_link_pattern`、`[extra.footer]` |
| 右侧大纲层级、编号剥离、`outline_level = false` | [版式与导航](@/showcase/layout.md) | `outline_level`、`outline_strip_numbering` |
| 代码块行号、语言标签、复制按钮 | [内容与组件](@/showcase/content.md#code) | `[markdown.highlighting]`、`copy_code` |
| GitHub 提示块、表格、任务列表、脚注 | [内容与组件](@/showcase/content.md) | `[markdown] github_alerts = true` |
| Badge 组件 | [内容与组件](@/showcase/content.md#badge) | 内容模板化（不设置 `skip_content_templating`） |
| 图片组件、自动图注、medium-zoom | [内容与组件](@/showcase/content.md#images) | `lightbox`、`image` 组件 |
| MathJax 公式（按需加载） | [内容与组件](@/showcase/content.md#math) | `math` |
| Pagefind 搜索、中文重排、`Ctrl K` | [搜索](@/showcase/search.md) | `pagefind`、`pagefind_branding` |
| 语言切换器、`hreflang`、逐语言文案 | [多语言](@/showcase/i18n.md) | `[languages.*]`、`language_names`、`[extra.i18n.*]` |
| 三态外观切换、焦点与键盘、减少动效 | [外观与无障碍](@/showcase/accessibility.md) | 内置，无开关 |
| 字体子集预加载、SRI、零运行时依赖 | [性能](@/showcase/performance.md) | `font_preload`、`integrity` |
| GitBook 导入、多书聚合 | [从 GitBook 迁移](@/guide/gitbook.md) | `gitbook2zola` |
| 可复用部署工作流、复合 Action、发布流水线 | [部署](@/guide/deployment.md) | `.github/workflows/*.yml` |

## 如何验证

本仓库的 CI 与 Pages 工作流对这份站点运行同一套门禁，本地也可以复现：

```sh
# 内链检查与构建（Zola → rss.xml 与 feed.rss/feed.xml 兼容别名 → Pagefind 索引）
zola check --skip-external-links
cargo run --release --manifest-path tools/Cargo.toml -p xtask -- build

# 产物审计（链接、锚点、图片 alt、SRI、CSS 引用）与规范规则
cargo run --release --manifest-path tools/Cargo.toml -p zola-sep-audit -- public --config=zola.toml --strict

# 浏览器验收：全部页面 × 桌面/移动，控制台零告警/零错误、无失败请求
cargo run --release --manifest-path tools/Cargo.toml -p zola-sep-e2e -- --site public --settle-ms 800
```

审计与浏览器验收也用于线上部署：`zola-sep-e2e --url https://docs.bsdcn.org/zola-vitepress-theme --pages <清单>` 直接对实际站点逐页检查控制台与请求。
