+++
title = "简介"
sort_by = "weight"
[extra]
nav_key = "_index"
edit_path = "_index.md"
+++

# Zola VitePress 主题

这是一套把 [FreeBSD 中文社区](https://bsdcn.org) 使用的 VitePress 主题迁移到 [Zola](https://www.getzola.org/) 的主题。版式、字体、配色、数学公式与移动端交互都与该站的 VitePress 配置保持一致，并额外提供从 GitBook（`SUMMARY.md`）项目导入内容的工具。

![Zola VitePress 主题](logo.svg)

## 主要特性

- **VitePress 版式**：固定导航栏、左侧栏、右侧页内目录、文档页脚与移动端抽屉，导航栏带优先级溢出（`⋯`）菜单。
- **字体与配色**：中文页面正文使用霞鹜文楷屏幕阅读版，品牌色、标题渐变与 OLED 纯黑夜间模式逐项复刻。
- **原生多语言**：语言切换浮层、移动端折叠面板与 `⋯` 菜单分组三种形态，字体栈按语言切换。
- **数学公式**：使用 MathJax 渲染 `$...$` 与 `$$...$$`，块级公式居中。
- **代码块**：行号、语言标签、悬停复制按钮与 GitHub Light/Dark 配色，全部由 CSS 作用在 Zola 原生结构上。
- **Pagefind 搜索**：中文分词、`Ctrl K` 快捷键与模态结果面板，左缘与正文首字对齐。
- **GitBook 兼容**：读取 `SUMMARY.md` 生成侧栏，保留章节层级与页面顺序。

> **提示与技巧**
>
> 主题仓库本身就是一个可运行的 Zola 站点，运行 `zola serve` 即可预览；迁移真实书籍请阅读[从 GitBook 迁移](@/guide/gitbook.md)。

## 目录结构

| 路径 | 说明 |
| ---- | ---- |
| `templates/` | Tera 模板与全局组件 |
| `sass/` | 主题样式，由 Zola 自动编译 |
| `static/` | 字体、图标、脚本与 Pagefind 运行时代码 |
| `tools/crates/gitbook2zola` | GitBook → Zola 内容转换器 |
| `presets/` | 可直接使用的站点预设（如 FreeBSD 中文社区） |

## 许可

主题以 BSD-2-Clause 许可发布。VitePress、Inter、霞鹜文楷、MathJax、Pagefind 等第三方资源的许可见 `THIRD-PARTY-NOTICES.md`。
