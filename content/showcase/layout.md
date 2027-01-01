+++
title = "版式与导航"
description = "演示顶栏下拉、第二行分类条、溢出菜单、侧栏、面包屑、翻页、页脚与大纲层级。"
date = 2026-12-22
weight = 1
[extra]
nav_key = "showcase/layout"
edit_path = "showcase/layout.md"
# 本页把大纲限制在 H2–H3，用来演示 outline_level 的 [min, max] 形式：
# 右侧目录只列出二级与三级标题，下面故意写的 H4 不会出现。
outline_level = [2, 3]
+++

# 版式与导航

这一页演示主题的文档壳层：顶栏、第二行分类条、侧栏、面包屑、页内大纲、文档页脚与站点页脚。你现在看到的所有元素都来自主题模板，没有站点自定义标记。

<!-- more -->

## 顶栏与下拉导航

顶栏第一行包含站名与 Logo、搜索框、导航、语言切换、三态外观切换、社交链接与移动端汉堡按钮：

- **下拉导航**：顶栏的“指南”和“能力演示”带 `items`，桌面端悬停或点击展开浮层，移动端变成手风琴，空间不足时整组收进 `⋯` 溢出菜单。`activeMatch` 是相对当前路径的正则，当前分组会保持高亮。
- **搜索框**：桌面端左缘与正文列（H1）对齐，显示 `search_prompt` 文案与 `Ctrl K` / `⌘ K` 快捷键提示。
- **语言切换**：本演示站配置了 `[languages.en]`，因此顶栏出现语言浮层；移动端抽屉里是折叠面板，`⋯` 菜单里是分组。详见[多语言](@/showcase/i18n.md)。
- **外观切换**：浅色 / 跟随系统 / 深色三态，展开为带勾选的菜单；移动端是三个分段按钮。详见[外观与无障碍](@/showcase/accessibility.md)。
- **社交链接**：右上角的 RSS 与 GitHub 图标来自 `social_links`，使用主题预编译的 Simple Icons。

```toml
[extra]
nav = [
  {
    text = "指南",
    texts = { en = "Guide" },
    activeMatch = "^/guide/",
    items = [
      { text = "快速开始", link = "@/guide/getting-started.md" },
      { text = "部署", link = "@/guide/deployment.md" },
    ],
  },
  { text = "GitHub", link = "https://github.com/FreeBSD-Ask/zola-vitepress-theme" },
]
```

## 第二行分类导航

本站配置了 `section_nav`，所以顶栏总高度是 64 + 45 = 109px，正文、侧栏与右侧大纲的顶部偏移随之调整（变量 `--vp-nav-height`；第一行仍是 `--vp-nav-bar-height` = 64px）：

- “主题文档”是下拉分类，列出指南与参考里的常用页面；
- “能力演示”只有一项，写成顶层 `link`，渲染为直接链接；
- “GitHub”是外部链接，自动带上新窗口属性。

```toml
[extra]
section_nav = [
  {
    title = "主题文档",
    activeMatch = "^/(guide|reference)/",
    items = [
      { text = "快速开始", link = "@/guide/getting-started.md", activeMatch = "^/guide/getting-started/" },
      { text = "部署", link = "@/guide/deployment.md", activeMatch = "^/guide/deployment/" },
    ],
  },
  { title = "能力演示", link = "@/showcase/_index.md", activeMatch = "^/showcase/" },
]
```

> **提示**
>
> 多书聚合站点不需要手写这份配置：`gitbook2zola build --config docs.json` 会根据每本书的 `group` 字段自动生成分类、`activeMatch` 与书目，并写入生成站点的 `zola.toml`。

## 侧栏与折叠

左侧目录按 `toc.json` 的顺序渲染，当前页所在分组自动展开并高亮。分组与条目都支持 `collapsed: true` 初始折叠；分组还可以带 `root: true`（隐藏标题行）或 `link`（把分组标题本身变成入口）。本站的[侧栏与 toc.json](@/reference/toc.md)演示了这些字段；没有 `toc.json` 的站点会从 section 树自动生成侧栏。

移动端侧栏是抽屉：打开后焦点被限制在抽屉内，背景内容设为 `inert`，Escape 或点击遮罩关闭并把焦点还给触发按钮。

## 面包屑与页脚

正文 H1 上方的面包屑只列祖先分节（站点根不进入；分节页显示自己）。每个文档页底部依次是：

- **编辑链接**：由 `edit_link_pattern` 生成，`:path` 替换为页面相对 `content/` 的路径；多书站点按页写入 `edit_link`。
- **最后更新于**：本演示站页面没有写 `updated` 字段，因此不显示；转换器生成的页面会从 Git 提交时间写入。日期格式由 `last_updated_date_style` / `last_updated_time_style` 控制（`Intl.DateTimeFormat`），`relative` 可显示相对时间。
- **上一页 / 下一页**：来自 `prev` / `next` 字段，按 `SUMMARY.md` 或手写顺序排列。
- **站点页脚**：`[extra.footer]` 配置后在首页与文档页都渲染，404 不显示；页面可用 `[extra] footer = false` 关闭。

## 大纲层级与编号剥离

本页在 front matter 里设置了：

```toml
[extra]
outline_level = [2, 3]
```

所以右侧“此页目录”与移动端“此页目录”下拉只列出二级和三级标题。`outline_level` 还支持 `deep`（H2–H6）、单个整数（如 `2`）与 `false`（完全隐藏大纲与移动端按钮）。`outline_strip_numbering = true`（默认）会去掉标题开头的章节编号（如 `7.2.1 `），完整标题保留在 `title` 属性里。

### 被限制的大纲层级

下面这个 H4 用来验证 `outline_level = [2, 3]` 的效果：它仍在正文里正常渲染并带锚点，只是不进入右侧大纲。

#### 这一级不会出现在右侧目录里

## 首页、404 与无侧栏页面

- **首页**：根 section 写 `[extra] layout = "home"` 或定义 `[extra.hero]` 时启用 `partials/home.html`，渲染 hero、按钮与特性网格，不使用文档壳层（没有侧栏与大纲）。本站[首页](@/_index.md)就是完整示例。
- **404**：`404.html` 使用 `not_found` 文案表，不显示侧栏、大纲与页脚，保留顶栏。构建后访问任意不存在的路径即可看到。
- **无侧栏页面**：没有 `toc.json`、根分节也没有页面与子分节时，文档页自动退化为单栏布局。

## 导航与布局选项速查

| 选项 | 作用 | 本站取值 |
| ---- | ---- | ---- |
| `sidebar_offset` | 左栏顶边跟随正文（`content`）或紧贴顶栏（`nav`） | `content` |
| `sidebar_render` | 侧栏渲染完整导航树（`full`）或只展开当前章节（`active-chapter`） | `full` |
| `nav_title_fit` | 站名区固定列宽省略（`column`）或按内容展开（`content`） | `column` |
| `outline_level` | 大纲层级 | `deep`（本页覆盖为 `[2, 3]`） |
| `outline_strip_numbering` | 大纲去掉章节编号 | `true` |
| `section_nav` | 第二行分类导航 | 三项（见上） |
| `[extra.footer]` | 站点页脚 | 说明、版权与 Logo |

所有选项与类型见[站点配置](@/guide/configuration.md)。
