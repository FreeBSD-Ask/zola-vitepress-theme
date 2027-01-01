+++
title = "侧栏与 toc.json"
description = "TOC v1 数据结构、侧栏读取顺序、折叠与分组入口、外部条目，以及没有 toc.json 时的自动侧栏。"
date = 2026-12-22
weight = 3
[extra]
nav_key = "reference/toc"
edit_path = "reference/toc.md"
+++

# 侧栏与 toc.json

侧栏数据由 `toc*.json` 提供（GitBook 转换器生成，或站点手写），主题按当前页面路径选择文件；找不到时回退到 section 树自动生成。

<!-- more -->

## 读取顺序

对当前页面 `doc`（路径如 `guide/deployment.md`）：

1. `toc.doc.<volume>.<chapter>[.<lang>].json`（路径至少三段时的章节级侧栏）
2. `toc.doc.<slug>[.<lang>].json`（顶层目录即书 slug 的多书站点）
3. `toc.<lang>.json`（多语言单书）
4. `toc.json`
5. 自动侧栏：根 section 的页面与子 section

页面可以用 front matter 的 `[extra] sidebar_toc = "<key>"` 显式指定 `toc.doc.<key>[.<lang>].json`。选择逻辑只认文件里存在非空 `groups` 数组的文件；没有 `groups` 的候选会被跳过。

## TOC v1 数据结构

```json
{
  "version": 1,
  "book": "handbook",
  "title": "FreeBSD 中文手册",
  "home": "@/handbook/_index.md",
  "groups": [
    {
      "title": "入门",
      "titles": { "en": "Basics" },
      "link": "@/handbook/_index.md",
      "keys": ["handbook/_index.md", "handbook/install.md"],
      "items": [
        {
          "title": "安装",
          "titles": { "en": "Installation" },
          "path": "@/handbook/install.md",
          "key": "handbook/install.md",
          "keys": ["handbook/install.md"]
        }
      ]
    }
  ]
}
```

### 顶层字段

| 字段 | 必填 | 说明 |
| ---- | ---- | ---- |
| `version` | 是 | 固定为整数 `1`；缺少该字段的文件按 1.x 旧形状处理 |
| `book` | 否 | 多书站点的书 slug，与 `toc.doc.<slug>.json` 的文件名一致，也是 `content/<slug>/` 的顶层目录名 |
| `title` | 否 | 当前文档标题；多书站点写入 docs.json 的 `title`（侧栏不单独渲染书名行，书名由顶部分类条与面包屑给出），单书站点省略 |
| `home` | 否 | 当前文档首页的内容路径（`@/…_index.md`），作为文档首页元数据；侧栏仍原样渲染全部条目（含首页条目），不按它隐藏首页项 |
| `groups` | 是 | 侧栏分组数组，顺序即显示顺序 |

### 分组字段

| 字段 | 类型 | 说明 |
| ---- | ---- | ---- |
| `title` | 字符串 | 分组标题；空字符串时只渲染条目列表 |
| `titles` | 表 | 语言码 → 标题；当前语言缺键时回退 `title` |
| `collapsed` | 布尔 | 初始折叠；当前页位于该分组内时忽略该值并强制展开 |
| `keys` | 数组 | 分组内全部条目的 `key` 并集（含 `.md`），用于高亮与展开判断 |
| `root` | 布尔 | GitBook `SUMMARY.md` 一级标题的包装组；为 `true` 时主题隐藏标题行并把条目直接作为顶层目录渲染 |
| `link` | 字符串 | 分组标题本身作为站内入口（`@/…md`）；设置后可省略 `items` |
| `items` | 数组 | 分组内条目 |

### 条目字段

| 字段 | 类型 | 说明 |
| ---- | ---- | ---- |
| `title` | 字符串 | 显示文案（必填） |
| `titles` | 表 | 语言码 → 文案；缺键回退 `title` |
| `path` | 字符串 | 站内页面路径，`@/` 开头并带 `.md`；按当前语言解析，缺译文回退默认语言，任何语言都不存在时隐藏 |
| `href` | 字符串 | 外链或站内根相对路径；只允许 `http`、`https`、`mailto`、`tel` 与 `/…`，外链自动新窗口打开 |
| `key` | 字符串 | 页面键，与 front matter 的 `nav_key` 逐字符相等时渲染 `aria-current="page"` |
| `keys` | 数组 | 条目及全部后代的 `key` 并集 |
| `collapsed` | 布尔 | 有 `children` 的条目初始折叠；当前页位于该分支时忽略 |
| `children` | 数组 | 子条目；出现时不得为空 |

`path` 与 `href` 互斥；外链条目不得带 `children`；分组必须至少有 `items` 或 `link` 之一。键（`key`、`keys`）写默认语言的逻辑路径（带 `.md`，不带 `.en` 后缀），与页面 `[extra] nav_key` 一致。

## 本站的用法

本站的 `toc.json` 演示了几种形态：

- 三个分组（指南、能力演示、参考）都用 `link` 把分组标题变成入口，指向各自的 `_index.md`；
- 每个条目与分组都带 `titles.en`，英文页面直接使用英文侧栏标题；
- 第四个分组“项目”设置 `collapsed: true`，初始折叠，里面是四个 `href` 外链条目（GitHub 仓库、Releases、CHANGELOG、贡献指南）。

## 没有 toc.json 时

主题会从 `content/_index.md` 的 section 树生成侧栏：

- 根 section 的页面组成一个标题为 `sidebar_menu_label` 的组；
- 每个 `_index.md` 成为一个分组，标题取分区的 `title`；
- 页面按 `weight` 排序，嵌套分节递归成子分组；
- 当前页的高亮仍按 front matter 的 `nav_key` 与页面的 `relative_path` 匹配。

普通 Zola 文档站不写 `toc.json` 也能得到可用的侧栏；需要完全自定义顺序、外部链接、逐语言标题或初始折叠时再提供 `toc.json`。

## 多书站点

`gitbook2zola build --config docs.json` 为每本书写一份 `toc.doc.<slug>.json`：`book` 是书 slug，`title` 与 `home` 取 `docs.json` 的 `title` 与本书首页，条目的 `key`/`keys` 带 `<slug>/` 前缀。主题按当前页面的顶层目录读取对应文件；根首页使用根 `toc.json`（每个分组是一个带 `link` 的书名入口）。数据契约与字段校验见仓库的 `schema/toc.schema.json`。
