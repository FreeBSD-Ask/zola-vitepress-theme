+++
title = "Front matter"
description = "页面与分区 front matter 字段，以及主题读取的 [extra] 键：nav_key、edit_path、prev/next、功能覆盖、首页与侧栏。"
date = 2026-12-22
weight = 1
[extra]
nav_key = "reference/front-matter"
edit_path = "reference/front-matter.md"
+++

# Front matter

Zola 的 front matter 写在 Markdown 文件顶部的 `+++` TOML 块里。这一页列出主题实际读取的字段；Zola 自身的字段（`title`、`description`、`date`、`weight`、`template`、`sort_by`、`aliases` 等）保持原有语义。

<!-- more -->

## 通用字段

| 字段 | 类型 | 说明 |
| ---- | ---- | ---- |
| `title` | 字符串 | 页面/分区标题；用于 `<title>`、面包屑、侧栏与大纲 |
| `description` | 字符串 | 页面描述；覆盖 `config.description` 输出到 meta description 与 Open Graph |
| `date` | 日期 | 页面日期；`seo.html` 输出 `article:published_time` |
| `<!-- more -->` | Markdown 标记 | 放在正文第一段之后：Zola 生成 `page.summary`，订阅模板与 Pagefind 摘要优先使用它；转换器会自动为带 Git 日期的页面插入 |
| `weight` | 整数 | 自动侧栏与 section 列表的排序权重 |
| `template` | 字符串 | 覆盖页面模板；默认 `page.html` / `section.html` |

## `[extra]` 字段

| 键 | 类型 | 说明 |
| ---- | ---- | ---- |
| `nav_key` | 字符串 | 侧栏高亮用的页面键；与 `toc.json` 条目的 `key` 逐字符相同（v1 写带 `.md` 的相对路径，如 `guide/deployment.md`）。不写时回退为页面的 `relative_path`，多数情况下仍能匹配并高亮；建议显式写出与 toc 的 key 一致的值 |
| `edit_path` | 字符串 | 相对 `content/` 的路径，替换 `edit_link_pattern` 的 `:path`；不写时用页面自身的 `relative_path` |
| `edit_link` | 字符串 | 绝对编辑地址（仅 `http(s)://`）；多书站点按页写入，优先于 `edit_link_pattern` |
| `updated` | 日期/字符串 | 页面“最后更新于”时间（转换器写入顶层 `updated` 与 `[extra] updated`，后者优先）；不写时不显示该行。顶层字段供 Zola sitemap/Atom，`[extra]` 字段供页脚与 JSON-LD |
| `prev` / `next` | 表 | 翻页卡片，`{ title = "…", path = "…" }`；`path` 为 `@/` 内容路径，由 `nav.href` 解析（缺失译文回退默认语言，无法解析则隐藏） |
| `math` | 布尔 | 覆盖站点 `math` 开关 |
| `lightbox` | 布尔 | 覆盖站点 `lightbox` 开关 |
| `copy_code` | 布尔 | 覆盖站点 `copy_code` 开关 |
| `outline_level` | 字符串/数字/数组/布尔 | 覆盖站点 `outline_level`（`deep`、2–6、`[min, max]`、`false`） |
| `footer` | 布尔 | 设为 `false` 关闭该页的站点页脚 |
| `og_image` | 字符串 | 覆盖站点的社交预览图 |
| `sidebar_toc` | 字符串 | 指定 `toc.doc.<key>[.<lang>].json` 作为本页侧栏（转换器用于大纲子页） |
| `font_preload` | 数组 | 本页追加的字体子集编号（转换器按页写入首屏用到的子集） |
| `no_page` | 布尔 | 分组章节没有自己的页面（转换器写 `render = false`）；面包屑渲染为纯文本而不是链接 |

功能覆盖（`math`、`lightbox`、`copy_code`、`outline_level`）的优先级：当前页 `[extra]` → 最近的父 section `[extra]` → 站点 `zola.toml` 的 `[extra]` → `theme.toml` 默认值。

## 首页与分区

根 section（`content/_index.md`）的 `[extra]` 决定首页布局：

```toml
[extra]
layout = "home"            # 或只定义 [extra.hero] 也会启用首页布局
[extra.hero]
name = "站点名"
text = "一句话定位"
tagline = "补充说明"
image = "logo.svg"         # 可选，相对 static/
imageAlt = "站点 Logo"
actions = [
  { text = "快速开始", link = "@/guide/getting-started.md", theme = "brand" },
  { text = "GitHub", link = "https://github.com/FreeBSD-Ask/zola-vitepress-theme", theme = "alt" },
]

[[extra.features]]
title = "特性标题"
details = "特性说明"
icon = "github"            # Simple Icons 名称，或 { svg = "<svg …>…</svg>" }
link = "@/guide/getting-started.md"
linkText = "了解更多"       # 省略时取 feature_link_text 文案
```

`hero` 的 `actions[].theme` 取 `brand` 或 `alt`；外链自动加 `target="_blank" rel="noopener noreferrer"`。`features` 的网格列数按数量自动选择（2 个两列、3 个三列、6 的倍数为六列、其余四列）。首页模板不渲染 section 正文，只渲染 hero、特性与站点页脚。

## 手写页面示例

```toml
+++
title = "部署"
description = "部署到 GitHub Pages 与 Vercel"
date = 2026-12-22
weight = 3
[extra]
nav_key = "guide/deployment"
edit_path = "guide/deployment.md"
+++
```

多语言页面使用 Zola 的文件名后缀：`deployment.en.md` 对应默认语言的 `deployment.md`；`nav_key` 始终写默认语言的逻辑路径（不带 `.en`），主题用 `relative_path` 的归一化结果与它比较。
