+++
title = "搜索"
description = "Pagefind 扩展版索引、Ctrl K 快捷键、中文查询重排、索引缺失提示与可访问性细节。"
date = 2026-12-22
weight = 3
[extra]
nav_key = "showcase/search"
edit_path = "showcase/search.md"
+++

# 搜索

搜索由 [Pagefind](https://pagefind.app/) 提供：索引在 `zola build` 之后生成，页面里的搜索界面只加载轻量的 `static/js/search.js`，Pagefind 本体与索引片段在首次打开搜索时才按需请求。

<!-- more -->

## 试一试

按 `Ctrl K`（macOS 为 `⌘ K`）或点击顶栏搜索框，然后输入：

- `部署`：中文双字查询，结果按标题与小节命中排序；
- `子模块`：应当优先命中[部署](@/guide/deployment.md#submodule-main)与[快速开始](@/guide/getting-started.md)；
- `pagefind`：英文查询，按 Pagefind 原生词级匹配；
- 一个不存在的词：显示 `search_empty_text` 文案。

支持方向键上下选择、`Enter` 打开、`Esc` 关闭；输入法组合输入（IME）期间不会触发跳转。鼠标悬停或键盘聚焦搜索框时会提前预取 Pagefind 运行时，第一次打开更快。

## 为什么用 pagefind_extended

标准版 Pagefind 只在空格处分词，整段汉字会被索引成一个巨型词，中文查询因此召回整页并高亮一大片。扩展版自带中文、日文、泰文分词，主题的安装脚本默认下载并校验扩展版：

```sh
INSTALL_DIR="$PWD/.local/bin" bash scripts/install-pagefind.sh
export PATH="$PWD/.local/bin:$PATH"
zola build
pagefind_extended --site public
```

转换器生成的站点自带 `build.sh`：优先调用 `pagefind_extended`，只有标准版 `pagefind` 时回退并打印告警。

## 中文查询重排

Pagefind 原生的词级 AND 排序对 3000 页以上的中文文档站不够用：“文件系统”会命中大量只含“系统”的长页面。`static/js/search.js` 对 CJK 查询额外取前 25 个候选，按以下信号重排：

1. 原始查询的精确短语是否出现在标题、小节或正文；
2. 标题与小节命中的权重高于正文；
3. 页面长度作为惩罚项，优先展示更聚焦的页面；
4. 优先展示命中短语的小节摘要。

英文等以空格分词的语言保持 Pagefind 的原始顺序，不改写连字符与符号。

## 配置与索引范围

```toml
[extra]
pagefind = true          # 渲染搜索框与搜索弹窗；关闭后完全不输出搜索界面
pagefind_branding = true # 弹窗页脚显示 “Search by Pagefind”；false 只保留快捷键提示
```

`pagefind.yml` 的 `exclude_selectors` 排除锚点、侧栏、右侧大纲、页脚与顶栏，索引只覆盖正文；`data-pagefind-ignore="all"` 的搜索框本身也不会进入索引。索引按 `<html lang>` 分语言建立，浏览器端只搜索当前语言。

## 未构建索引时

`pagefind` 为 `true` 但尚未运行 Pagefind 时（例如 `zola serve` 或只执行了 `zola build`），打开搜索会显示 `search_index_missing` 提示，而不是一个点不动的搜索框：

```toml
[extra.i18n.zh-CN]
search_index_missing = "搜索索引尚未生成。请先运行 zola build 与 pagefind_extended --site public。"
```

## 可访问性与安全

- 搜索按钮的可见文字包含在可访问名称里（WCAG 2.5.3 Label in Name），窄屏隐藏文字后仍有 `aria-label`。
- 输入框是 `role="combobox"`，结果列表通过 `aria-activedescendant` 与 `aria-expanded` 同步状态；空结果时列表不暴露 `role`。
- 弹窗打开时正文与侧栏设为 `inert`，Tab 限制在弹窗内，关闭后焦点回到触发按钮；搜索结果选中项使用品牌色配站点底色。
- Pagefind 摘要渲染是主题里唯一使用 `innerHTML` 的地方，且先经过 `sanitizeExcerpt()` 白名单清洗，只保留无属性的 `<mark>`。
