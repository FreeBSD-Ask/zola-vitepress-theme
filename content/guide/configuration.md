+++
title = "站点配置"
date = 2026-12-05
weight = 2
[extra]
nav_key = "guide/configuration"
edit_path = "guide/configuration.md"
+++

# 站点配置

主题的所有可调项都放在 `zola.toml` 的 `[extra]` 中；未设置时使用 `theme.toml` 的默认值。

演示站的 `zola.toml` 列出了全部选项；下表按用途说明。未写出的键使用 `theme.toml` 中的同名默认值。

多文档站点由 `gitbook2zola build --config` 生成，项目配置（如聚合站点的 `site.toml`）与主题配置分离：站点身份和构建输入（`title`、`description`、`default_language`、`analytics_google`、`nav_extra`、`social_links`、`[footer]`、首页 Markdown 等）写在顶层；主题选项的覆盖写在 `[extra]` 表中，构建器会把其中的键**通用透传**到生成的 `zola.toml`（包括尚未在构建器里强类型的主题新选项、`i18n`、`language_names`、`font_preload` 等嵌套表），未写出的键由 Zola 递归合并主题 `theme.toml` 的默认值。Zola 顶层设置（`minify_html`、`feed_limit`、`markdown.highlighting`、`generate_sitemap` 等）可在可选的 `[zola]` 表中覆盖，键会按白名单校验。

## 品牌、导航与布局

| 选项 | 类型 | 默认值 | 说明 |
| ---- | ---- | ------ | ---- |
| `site_title` | 字符串 | 站点标题 | 导航栏左侧显示的名称 |
| `logo` | 字符串 | 空 | 相对 `static/` 的 Logo 路径 |
| `logo_width` | 整数 | `32` | Logo 宽度（像素） |
| `logo_height` | 整数 | `32` | Logo 高度（像素） |
| `favicon` | 字符串 | `logo.svg` | 站点图标路径 |
| `og_image` | 字符串 | 空 | 社交预览图（`static/` 路径或绝对 URL） |
| `og_locale` | 字符串 | 空 | Open Graph locale，如 `zh_CN`；空则用语言代码 |
| `custom_css` | 字符串 | 空 | 相对于 `static/` 的站点样式表，在 `main.css` 之后加载 |
| `feed_url` | 字符串 | 空 | 默认语言 RSS 自动发现地址（如 `/feed.rss` 别名）；其他语言使用 Zola 生成的 feed |
| `sidebar_offset` | 字符串 | `content` | 桌面端左栏顶边：`content` 跟随正文列顶边；`nav` 紧贴顶栏下沿并占满剩余高度 |
| `nav_title_fit` | 字符串 | `column` | 顶栏站名区宽度：`column` 固定为侧栏列宽、超出省略；`content` 按站名内容展开、不截断 |
| `outline_strip_numbering` | 布尔 | `true` | 目录标签去掉开头的章节编号（完整标题保留在 `title` 属性） |
| `font_preload` | 数组 | 五个首屏子集 | 每页预加载的字体子集路径（相对 `static/`）；空数组关闭 |
| `font_preload_extra` | 数组 | `[]` | 每页额外追加的子集编号 |
| `apple_mobile_web_app_title` | 字符串 | 站点标题 | iOS 主屏幕标题 |
| `apple_mobile_web_app_status_bar_style` | 字符串 | `default` | iOS 状态栏样式：`default`、`black` 或 `black-translucent` |
| `nav` | 数组 | `[]` | 顶部导航，元素为 `{ text, texts, link }` |
| `social_links` | 数组 | `[]` | 右上角社交链接，元素为 `{ icon, link, label }` |
| `outline_level` | 字符串/数字/数组 | `deep` | 页内目录层级：`deep`、单层或 `[min, max]` |

## 界面文案

顶层选项给出**中性英文默认值**，任何未提供翻译的语言都回落到英文；主题同时附带完整的 `[extra.i18n.en]` 与 `[extra.i18n.zh-CN]` 两份文案，Zola 会与站点配置递归合并，站点只需覆盖想改的键：

| 选项 | 默认值 |
| ---- | ------ |
| `nav_menu_label` | `Main Navigation` |
| `menu_label` | `Menu` |
| `extra_menu_label` | `More options` |
| `skip_to_content_label` | `Skip to content` |
| `outline_label` | `On this page` |
| `outline_close_label` | `Close` |
| `sidebar_menu_label` | `Menu` |
| `return_to_top_label` | `Return to top` |
| `dark_mode_switch_label` | `Theme` |
| `light_mode_switch_title` | `Switch to light mode` |
| `dark_mode_switch_title` | `Switch to dark mode` |
| `auto_mode_switch_title` | `Use system theme` |
| `light_mode_option` | `Light` |
| `auto_mode_option` | `System` |
| `dark_mode_option` | `Dark` |
| `appearance_label_separator` | `": "` |
| `breadcrumb_label` | `Breadcrumb` |
| `section_nav_label` | `Sections` |
| `lang_menu_label` | `Languages` |
| `search_label` | `Search` |
| `search_prompt` | `Ask or search…` |
| `search_placeholder` | `Search docs` |
| `search_empty_text` | `No results found` |
| `search_loading_text` | `Searching…` |
| `search_heading` | `Total: {{searchResult}} search results` |
| `search_close` | `Close search` |
| `search_detail` | `Display detailed list` |
| `search_reset` | `Reset search` |
| `search_by` | `Search by` |
| `search_select` | `to select` |
| `search_navigate` | `to navigate` |
| `search_index_missing` | `The search index has not been built yet. Run zola build and pagefind_extended --site public first.` |
| `search_key_enter_label` | `Enter key` |
| `search_key_arrow_down_label` | `Arrow down` |
| `search_key_arrow_up_label` | `Arrow up` |
| `search_key_escape_label` | `Escape key` |
| `not_found_title` | `Page not found` |
| `not_found_link_text` | `Back to home` |
| `edit_link_text` | `Edit this page on GitHub` |
| `last_updated_text` | `Last updated:` |
| `prev_text` | `Previous` |
| `next_text` | `Next` |
| `copy_code_label` | `Copy` |
| `copied_label` | `Copied` |
| `feature_link_text` | `Learn more` |
| `toggle_section_label` | `Toggle section` |
| `sidebar_nav_label` | `Sidebar navigation` |
| `pager_label` | `Pager` |
| `table_scroll_label` | `Scrollable table` |

语言相关的呈现不再由模板或脚本猜语言代码：外观按钮的分隔符取 `appearance_label_separator`（`[extra.i18n.<lang>]` 可为中文写成 `：`）；搜索索引缺失提示取 `search_index_missing`；404 页的 `title`/`link_text` 留空时回退 `not_found_title` / `not_found_link_text`。标题锚点的 `aria-label` 由 Zola 用独立上下文渲染 `anchor-link.html`，该模板无法读取 `config.extra`，需要本地化时由站点覆写 `templates/anchor-link.html`。

新增或修改文案后运行 `cargo run -p xtask -- check-ui-strings`（在 `tools/` 下），它会校验主题、演示站与模板默认表的键集一致。

## 导航、侧栏与布局

- `nav` 条目支持 `text`/`link`/`texts`，也支持 `items`（下拉分组）、`activeMatch`（相对当前路径的正则）、`target`、`rel` 与 `noIcon`。下拉在桌面端是浮层，移动端是手风琴，空间不足时整组收进 `⋯` 菜单。
- `section_nav` 是顶栏第二行的图书分类导航。每项写 `title`、`activeMatch`（匹配当前路径的正则）与 `items`（书目，含 `text`、`link`、可选 `activeMatch` 与 `subtitle`）；只有一本书的分类可再写顶层 `link`，渲染为直接链接，其余分类点击展开书目。该数组非空时，`<html>` 会带 `has-section-nav` 类，顶栏总高度从 64px 变为 64 + 45 = 109px，第一行的高度变量 `--vp-nav-bar-height` 保持不变。多书构建器会根据 `docs.json` 的 `group` 自动生成这份配置。
- `outline_level` 支持 `deep`、单个数字、`[min, max]` 与 `false`（完全隐藏右侧大纲与移动端大纲按钮）。
- `toc.json` 的分组与条目支持 `collapsed: true` 初始折叠；当前页所在的分组会自动展开。分组还支持 `root: true`（GitBook SUMMARY 一级标题包装组，主题隐藏其标题行）与 `link`（把分组标题本身渲染为站内页面入口；设置后可省略 `items`）；转换器生成的数据会显式写出这些字段，主题不再按标题文字判断。
- Logo 使用 `logo`、`logo_dark`、`logo_alt`、`logo_link`、`logo_width`、`logo_height`；`show_site_title = false` 隐藏标题文字。这些是独立键而不是嵌套表，因为 Zola 拒绝把字符串主题默认值与布尔/表覆盖合并。
- 首页布局：根 section 的 front matter `[extra] layout = "home"`（或定义 `[extra.hero]`）启用 hero 与特性网格。`hero` 支持 `name`、`text`、`tagline`、`image`、`imageAlt`、`actions`（`text`/`link`/`theme`/`target`/`rel`），`features` 支持 `title`、`details`、`icon`、`link`、`linkText`（未写 `linkText` 时取 i18n 键 `feature_link_text`）。
- 内容启用 Tera 时（`skip_content_templating` 不排除该页面）可用 Badge：`{{<badge text="新" type="tip" />}}`，类型为 `tip`、`info`、`warning`、`danger`。

## 页脚与 404

| 选项 | 类型 | 默认值 | 说明 |
| ---- | ---- | ------ | ---- |
| `edit_link_pattern` | 字符串 | 空 | 编辑链接模板，`:path` 会替换为页面路径 |
| `last_updated_date_style` | 字符串 | `full` | “最后更新于”的 Intl `dateStyle`（`full/long/medium/short/none`），或 `relative` 显示相对时间 |
| `last_updated_time_style` | 字符串 | `full` | “最后更新于”的 Intl `timeStyle`（`none` 只显示日期） |
| `last_updated_locale` | 字符串 | 空 | 强制时间戳语言；留空使用浏览器语言 |
| `footer.message` | 字符串 | 空 | 站点页脚说明；首页与文档页（含带侧栏的页面）都渲染，404 不显示 |
| `footer.copyright` | 字符串 | 空 | 站点页脚版权行 |
| `footer.logo` | 字符串 | 空 | 页脚 Logo 的 `static/` 相对路径（站内资源路径校验） |
| `footer.logo_alt` | 字符串 | 空 | 页脚 Logo 的替代文字 |
| `not_found.code` | 字符串 | `404` | 404 页面顶部代码 |
| `not_found.title` | 字符串 | 空 | 404 页面标题；空则回退 i18n 键 `not_found_title` |
| `not_found.quote` | 字符串 | 空 | 404 页面引文；站点可在自己的配置里写入口吻文案 |
| `not_found.link_text` | 字符串 | 空 | 404 页面返回链接文字；空则回退 i18n 键 `not_found_link_text` |
| `not_found.link` | 字符串 | 空 | 返回链接地址；空则指向站点首页 |
| `not_found.link_label` | 字符串 | 空 | 返回链接的 `aria-label` 补充说明 |

## 功能与统计

| 选项 | 类型 | 默认值 | 说明 |
| ---- | ---- | ------ | ---- |
| `math` | 布尔 | `true` | 是否启用 MathJax；页面/分区 `[extra] math = false/true` 可覆盖，正文检测到公式分隔符才加载 |
| `lightbox` | 布尔 | `true` | 是否启用图片缩放；页面/分区可覆盖；链接图片不接管，`data-no-zoom` 可单独关闭 |
| `copy_code` | 布尔 | `true` | 是否为代码块追加复制按钮；页面/分区可覆盖。按钮是常驻的文字按钮，文案取 `copy_code_label` / `copied_label`；启用后代码块不再显示语言标签 |
| `integrity` | 布尔 | `true` | 为本地 CSS/JS 输出 SRI；CDN 或代理会改写资源时设为 `false` |
| `pagefind` | 布尔 | `false` | 是否渲染搜索界面；启用后需在 `zola build` 之后运行 `pagefind_extended --site public`（中文/日文/泰文必须用扩展版） |
| `pagefind_branding` | 布尔 | `true` | 搜索弹窗页脚是否显示 Pagefind 署名链接；`false` 仅保留快捷键提示 |
| `analytics_google` | 字符串 | 空 | Google Analytics 的 `G-` id；空则不加载 |
| `analytics_google_loader` | 字符串 | 空 | gtag 加载脚本的 id；空则同 `analytics_google` |

正文里 `alt` 非空、不位于链接内的独立图片会以 `alt` 生成 `figcaption`（包在 `figure.vp-figure` 中）。个别图片不需要题注时，在 Markdown 的图片属性里加 `data-no-caption`。

## 安全

- 本地 `main.css`、`fonts.css`、`theme.js`、`search.js` 与 medium-zoom 默认带 `integrity`（sha384）与 `crossorigin`；`integrity = false` 仅用于 CDN/代理会改写资源的部署。
- 主题不使用运行时第三方 CDN；MathJax、Pagefind 与 medium-zoom 均随主题分发。Google Analytics 仅在配置 `analytics_google` 后加载。
- 转换器会拒绝逃出源目录/输出目录的路径，并过滤 `javascript:`、`data:`、`vbscript:`、`file:` 链接；导入的书稿仍应视为可信内容（Zola 会渲染 Markdown 中的原始 HTML）。
- 多书 `site.toml` 的通用 `[extra]` 透传拒绝键名与字符串值中的控制字符（含 C1）；`[zola]` 的 `feed_filenames` 只接受单段安全文件名，`skip_content_templating` 只接受站内相对 glob；`--theme-path` 的 `theme.toml` 顶层 `name` 必须是安全单段目录名（仅字母、数字、`.`、`_`、`-`，不能是 `.` 或 `..`），否则构建停止。`--site-assets` 拒绝符号链接与越界路径，并按规范化已访问目录集合防重解析环。
- 主题不内置 CSP：内联脚本、MathJax 与 Pagefind 的动态导入使严格 CSP 需要按站点定制；需要时在托管层添加。

## 设置优先级

`math`、`lightbox`、`copy_code`、`outline_level` 支持三级覆盖：

1. 当前页面 front matter 的 `[extra]`；
2. 最近的父 section 的 `[extra]`；
3. 站点 `zola.toml` 的 `[extra]`，最后回退到 `theme.toml` 默认值。

例如整个 `guide/` 分区关闭 MathJax，但其中某一页需要公式：

```toml
# content/guide/_index.md
[extra]
math = false

# content/guide/formula.md
[extra]
math = true
```

`outline_level` 还接受整数（只显示该级）或 `[min, max]`；`deep` 等价于 2–6 级。

## 侧栏来源

侧栏优先读取转换器生成的 `toc.json`/`toc.<lang>.json`，保留 `SUMMARY.md` 的顺序、标题和外部链接。没有 `toc.json` 时，主题会从 `content/_index.md` 的 section 树自动生成侧栏：根页面一组的标题取 `sidebar_menu_label`，每个 `_index.md` 成为分组，页面按 `weight` 排序。因此普通 Zola 文档站不跑转换器也能得到可用的侧栏；需要完全自定义顺序时再提供 `toc.json`。

## 图片组件

Markdown 图片保持原样（与参考站一致，eager 加载）。需要尺寸、懒加载或图注时，在允许内容模板化的站点里使用 `image` 组件：

```markdown
{{< image src="diagram.png" alt="架构图" caption="图 1：架构" />}}
```

组件会按“页面同目录资源 → `static/`”解析路径，用 `get_image_metadata` 写入 `width`/`height`，并追加 `loading="lazy" decoding="async"`。`zoom=false` 可退出 medium-zoom，`class` 可加自定义类。注意：`gitbook2zola` 生成的站点默认设置 `skip_content_templating = ["**/*.md"]`，书稿里的组件调用不会被求值；这类站点应继续使用 Markdown 图片，或去掉该配置并自行处理内容中的 `{{`。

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

`link` 以 `@/` 开头时按 Zola 内部链接解析；当前语言缺少对应译文时回退到默认语言，任何语言都不存在时隐藏该条目。以 `http://` 或 `https://` 开头时作为外链；其他写法按站点根路径解析。

`social_links` 的 `icon` 可以是主题预编译的 Simple Icons 名称（`bilibili`、`discord`、`github`、`gitlab`、`gitee`、`mastodon`、`rss`、`telegram`、`x`、`youtube`），也可以是 `{ svg = "<svg …>" }` 内联图标；内联 SVG 只允许单个闭合的 `<svg>` 根、表现类元素（`path`/`g`/`circle`/`rect` 等）与普通属性，含实体、事件属性、`href`/`src`/`style`/`xlink` 或白名单外标签的值会被拒绝而不输出。导航栏只渲染配置里的条目；主题不会额外添加入口。

## 字体

`zh-CN` 页面的正文字体栈以霞鹜文楷屏幕阅读版（`LXGW WenKai GB Screen`）打头，其后是 `Inter Core` 与系统 CJK 字体；代码使用霞鹜文楷等宽版。粗体沿用正文字体栈（霞鹜文楷只有一个字重，浏览器会合成粗体）。`ja`、`ko` 页面使用 VitePress 2 的默认语言字体栈。

如需让西文优先使用 Inter、仅中文落到霞鹜文楷，可按 VitePress 官方建议把 `Inter Core` 放到栈首。在站点自己的 `sass/` 中覆盖即可：

```scss
[lang]:where(:lang(zh)) {
  --vp-font-family-base: "Inter Core", "LXGW WenKai GB Screen", "PingFang SC", "Microsoft YaHei", sans-serif;
}
```

字体文件与 `static/css/fonts.css` 可用 `cargo run -p xtask -- build-fonts`（在 `tools/` 下）重新生成；Noto Sans SC 不再随主题分发。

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

语言代码即 `<html lang>`，也是翻译文件的后缀（`page.en.md`）。Zola 不会把当前语言的 `[translations]` 表暴露给模板，因此切换器里当前语言的显示名放 `extra.language_names`；其他语言优先用 `extra.language_names`，缺失时用该语言的 `[languages.<code>.translations] language_name`，再退到语言代码。界面文案放 `extra.i18n.<lang>`。只要配置了 `[languages]`，切换器就会出现在导航栏（浮层）、移动端抽屉（折叠面板）与 `⋯` 菜单（分组）三处；目标页面有译文时直接链接译文，否则回到该语言首页，连首页也不存在时省略该语言。

## 搜索

搜索界面由 Pagefind 提供，索引在 `zola build` 之后生成：

```sh
zola build
pagefind_extended --site public
```

`pagefind_extended` 使用官方发布的独立二进制，从 [Pagefind 发布页](https://github.com/Pagefind/pagefind/releases) 下载文件名带 `pagefind_extended-` 前缀的压缩包并解压到 `PATH` 即可，不需要 Node.js 或 bun。中文、日文、泰文必须使用扩展版，标准版不会切分没有空格的文本；仓库的 `scripts/install-pagefind.sh` 会按平台安装扩展版并校验 SHA-256。

Pagefind 按 `<html lang>` 分别建索引，浏览器端也只搜索当前语言；中文/日文/泰文查询在客户端按词切分，英文等以空格分词的语言保持原样（不会改写连字符或符号）。

```toml
[extra]
search_label = "搜索"
search_placeholder = "搜索文档"
search_empty_text = "空空如也"
search_heading = "共: {{searchResult}} 条结果"
```

桌面端搜索框左缘与正文列左缘（H1 左缘）对齐，不随段落 2em 首行缩进移动；位置由 `sass/_custom.scss` 的 `.VPNavBar .content-body > .search` 控制。

## 代码块

代码块直接使用 Zola 的 `pre.giallo` 结构，主题用 CSS 补齐 VitePress 的包装外观：

- 行号由 CSS 计数器逐行生成，横向滚动时固定在左侧；
- 语言标签读取 `data-label`（作者书写的别名）或 `data-lang`（Giallo 的语法名）；
- 复制按钮由 `static/js/theme.js` 追加，为常驻文字按钮；复制成功后短暂显示“已复制”。

要让标签显示为书写的别名（如 `sh` 而不是 `shellscript`），在围栏信息里加 `label=`：

````md
```sh,label=sh
````

转换器会自动为 GitBook 内容补上这一标注。`zola.toml` 需要设置 `data_attr_position = "pre"`，标签才能读到属性。
