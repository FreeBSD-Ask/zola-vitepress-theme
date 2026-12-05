+++
title = "站点配置"
weight = 2
[extra]
nav_key = "guide/configuration"
edit_path = "guide/configuration.md"
+++

# 站点配置

主题的所有可调项都放在 `zola.toml` 的 `[extra]` 中；未设置时使用 `theme.toml` 的默认值。

## 常用选项

| 选项 | 类型 | 默认值 | 说明 |
| ---- | ---- | ------ | ---- |
| `site_title` | 字符串 | 站点标题 | 导航栏左侧显示的名称 |
| `logo` | 字符串 | 空 | 相对 `static/` 的 Logo 路径 |
| `nav` | 数组 | `[]` | 顶部导航，元素为 `{ text, texts, link }` |
| `social_links` | 数组 | `[]` | 右上角社交链接，元素为 `{ icon, link, label }` |
| `language_names` | 表 | `{}` | 各语言的显示名，键为语言代码 |
| `i18n` | 表 | `{}` | 逐语言界面文案：`[extra.i18n.<lang>]` |
| `outline_level` | 字符串/数字/数组 | `deep` | 页内目录层级：`deep`、单层或 `[min, max]` |
| `edit_link_pattern` | 字符串 | 空 | 编辑链接模板，`:path` 会替换为页面路径 |
| `math` | 布尔 | `true` | 是否加载 MathJax |
| `lightbox` | 布尔 | `true` | 是否启用图片缩放 |
| `pagefind` | 布尔 | `true` | 是否加载搜索界面 |
| `giscus` | 布尔 | `false` | 是否显示 Giscus 评论 |

## 导航与社交链接

```toml
[extra]
nav = [
  { text = "目录", link = "@/mu-lu.md", texts = { en = "Contents" } },
  { text = "GitHub", link = "https://github.com/example/repo" }
]
social_links = [
  { icon = "rss", link = "/feed.rss", label = "RSS" },
  { icon = "github", link = "https://github.com/example/repo", label = "GitHub" }
]
```

`link` 以 `@/` 开头时按 Zola 内部链接解析；以 `http://` 或 `https://` 开头时作为外链；其他写法按站点根路径解析。

`social_links` 的 `icon` 可以是主题预编译的 Simple Icons 名称（`bilibili`、`discord`、`github`、`gitlab`、`gitee`、`mastodon`、`rss`、`telegram`、`x`、`youtube`），也可以是 `{ svg = "<svg …>" }` 内联图标。导航栏只渲染配置里的条目；主题不会额外添加入口。

## 字体

`zh-CN` 页面的正文字体栈以霞鹜文楷屏幕阅读版（`LXGW WenKai GB Screen`）打头，其后是 `Inter Core` 与系统 CJK 字体；代码使用霞鹜文楷等宽版。粗体沿用正文字体栈（霞鹜文楷只有一个字重，浏览器会合成粗体）。`ja`、`ko` 页面使用 VitePress 2 的默认语言字体栈。

如需让西文优先使用 Inter、仅中文落到霞鹜文楷，可按 VitePress 官方建议把 `Inter Core` 放到栈首。在站点自己的 `sass/` 中覆盖即可：

```scss
[lang]:where(:lang(zh)) {
  --vp-font-family-base: "Inter Core", "LXGW WenKai GB Screen", "PingFang SC", "Microsoft YaHei", sans-serif;
}
```

字体文件与 `static/css/fonts.css` 可用 `bun run bin/build-fonts.ts` 重新生成；Noto Sans SC 不再随主题分发。

## 多语言

```toml
default_language = "zh-CN"

[languages.en]
title = "My docs (EN)"
[languages.en.translations]
language_name = "English"

[extra.language_names]
"zh-CN" = "简体中文"
en = "English"

[extra.i18n.en]
outline_label = "On this page"
sidebar_menu_label = "Menu"
```

语言代码即 `<html lang>`，也是翻译文件的后缀（`page.en.md`）。Zola 不会把当前语言的 `[translations]` 表暴露给模板，因此切换器显示名放 `extra.language_names`，界面文案放 `extra.i18n.<lang>`。切换器会出现在导航栏（浮层）、移动端抽屉（折叠面板）与 `⋯` 菜单（分组）三处；目标页面有译文时直接链接译文，否则回到该语言首页。

## 搜索

搜索界面由 Pagefind 提供，索引在 `zola build` 之后生成：

```sh
zola build
bun x pagefind --site public
```

```toml
[extra]
search_label = "搜索"
search_placeholder = "搜索文档"
search_empty_text = "空空如也"
search_heading = "共: {{searchResult}} 条结果"
```

搜索框左缘与正文首字对齐：正文段落有 2em 首行缩进，主题据此把搜索框右移 2rem。若改动了首行缩进，可同步调整 `sass/_custom.scss` 中的 `.VPNavBar .content-body > .search`。

## 评论

```toml
[extra]
giscus = true
giscus_repo = "user/repo"
giscus_repo_id = "R_kgDO..."
giscus_category = "General"
giscus_category_id = "DIC_kwDO..."
```

评论容器位于文档页脚之后，主题切换时会同步 Giscus 的明暗主题。

## 代码块

代码块直接使用 Zola 的 `pre.giallo` 结构，主题用 CSS 补齐 VitePress 的包装外观：

- 行号由 CSS 计数器逐行生成，横向滚动时固定在左侧；
- 语言标签读取 `data-label`（作者书写的别名）或 `data-lang`（Giallo 的语法名）；
- 复制按钮由 `static/js/theme.js` 追加，悬停显示。

要让标签显示为书写的别名（如 `sh` 而不是 `shellscript`），在围栏信息里加 `label=`：

````
```sh,label=sh
````

转换器会自动为 GitBook 内容补上这一标注。`zola.toml` 需要设置 `data_attr_position = "pre"`，标签才能读到属性。
