+++
title = "站点配置"
description = "主题 [extra] 全部选项：品牌、布局、导航、页脚、多语言、功能开关、界面文案与安全约定。"
date = 2026-12-05
weight = 2
[extra]
nav_key = "guide/configuration"
edit_path = "guide/configuration.md"
+++

# 站点配置

主题的所有可调项都放在 `zola.toml` 的 `[extra]` 中；未设置时使用 `theme.toml` 的默认值。作为主题安装时，Zola 会把 `theme.toml` 的 `[extra]` 与站点 `[extra]` **递归合并**，站点只写想改的键，标量以站点为准。

<!-- more -->

本仓库的 `zola.toml` 是可直接复制的完整参考：它列出了全部主题选项，包括本演示站用到的 `section_nav`、`[extra.footer]`、`[languages.en]` 与完整中文文案表。

> **提示**
>
> 配置类型必须与 `theme.toml` 的默认值一致：Zola 合并时不做联合类型。字符串默认值不能改成布尔或表（例如 `site_title` 不能写 `false`，要隐藏站名请用 `show_site_title = false`；`logo` 不能写表，深色 Logo 用独立的 `logo_dark`）。需要“关闭 / 多值”语义时使用独立键。

## 品牌、SEO 与站点元数据

| 选项 | 类型 | 默认值 | 说明 |
| ---- | ---- | ------ | ---- |
| `site_title` | 字符串 | 空 | 导航栏左侧显示的名称；空则回退 `config.title` |
| `show_site_title` | 布尔 | `true` | 设为 `false` 隐藏站名文字（Logo 仍显示） |
| `logo` | 字符串 | 空 | 相对 `static/` 的 Logo 路径，或 `https://`/`//`/`data:` 外链（外链不拼站点域名、不加内容哈希，需 CSP `img-src` 放行） |
| `logo_dark` | 字符串 | 空 | 深色模式 Logo；与 `logo` 同时配置时按主题切换 |
| `logo_alt` | 字符串 | 空 | Logo 的替代文字 |
| `logo_link` | 字符串 | `/` | Logo 与站名的链接；支持 `@/` 内部链接 |
| `logo_width` / `logo_height` | 整数 | `32` | Logo 显示尺寸（像素） |
| `favicon` | 字符串 | `logo.svg` | 站点图标路径；主题只附带 `logo.svg`，默认值避免未配置图标的站点请求 `/favicon.ico` 得到 404 |
| `favicon_version` | 字符串 | `3` | 已废弃（保留键以兼容旧配置，模板不再读取）：favicon 改用 Zola `get_url(..., cachebust=true)` 的内容哈希 `?h=`，替换文件自动换 URL |
| `og_image` | 字符串 | 空 | 社交预览图（`static/` 路径或绝对 URL）；页面可用 `[extra] og_image` 覆盖 |
| `og_locale` | 字符串 | 空 | Open Graph locale，如 `zh_CN`；空则由语言代码把 `-` 换成 `_` |
| `twitter_site` | 字符串 | 空 | Twitter 卡片站点署名（如 `@handle`）；空则不输出 `twitter:site` |
| `twitter_creator` | 字符串 | 空 | Twitter 卡片作者署名；空则不输出 `twitter:creator` |
| `custom_css` | 字符串 | 空 | 相对于 `static/` 的站点样式表，在 `main.css` 之后加载；启用 `integrity` 时同样输出 SRI |
| `stylesheets` | 数组 | `[]` | 站点级附加样式表（`static/` 相对路径列表）；页面可用 `[extra] stylesheets` 覆盖。只接受站内静态路径，scheme 或 `//` 写法会被忽略 |
| `feed_url` | 字符串 | 空 | 可选的外部或自定义订阅地址（站内路径随 `base_url` 解析，也接受 http(s) 绝对地址）；留空时 `<head>` 只按 `config.feed_filenames`（主题与转换器默认 `["rss.xml", "atom.xml"]`）自动发现原生 `/rss.xml`、`/atom.xml`。`feed_url` 指向的旧 `/feed.rss`、`/feed.xml` 地址由 `build-site.sh` 不限深度生成兼容副本（`FEED_RSS_ALIAS=0` 关闭）。非默认语言的 feed 由 `[languages.<code>]` 的 `generate_feeds` 控制（未配置时 Zola 对非默认语言不生成 feed，`<head>` 也不再误报）。页面正文第一段后写 `<!-- more -->` 会生成 `page.summary`，三个 feed 模板优先输出摘要而不是整页 HTML |
| `apple_mobile_web_app_title` | 字符串 | 空 | iOS 主屏幕标题；空则回退站点标题 |
| `apple_mobile_web_app_status_bar_style` | 字符串 | `default` | iOS 状态栏样式：`default`、`black` 或 `black-translucent` |

`<head>` 中的 `description`、canonical、Open Graph、Twitter Card 与 `hreflang` 由 `templates/components/seo.html` 输出；`hreflang` 只对真实译文输出，回退到其他语言首页不算译文。同一组件还输出 JSON-LD 结构化数据（首页 `WebSite`、页面 `Article`、其他分节 `WebPage`，发布者 `logo` 支持外链），面包屑页面另由 `partials/breadcrumb.html` 输出 `BreadcrumbList`（当前页自身不渲染成链接）；`base.html` 输出 `<meta name="theme-color">`（明暗背景 `#ffffff`/`#000000`），并随外观切换由外置 `js/theme-init.js`（`<head>` 同步加载防闪烁）与 `theme.js` 同步。站点可以覆写这些组件而不必复制整个 `base.html`。

### `[extra.zvt]` 覆盖命名空间

`theme.toml` 的 `[extra]` 保持扁平默认值；站点既可以在 `[extra]` 下覆盖键，也可以把任意选项写进 `[extra.zvt]` 命名空间（`extra.zvt.<key>` 优先于同层 `extra.<key>`，`false`、空字符串与空数组都会作为显式值覆盖默认值）：

```toml
[extra]
math = true

[extra.zvt]
math = false          # 覆盖同层 [extra] 的 math
feed_url = ""         # 显式清空
```

覆盖优先级（从高到低）：页面或分节所在 section 的 `extra.zvt[key]` → 该 section 的 `extra[key]` → 逐级向上全部祖先 section（最近父节先查，一直查到站点根）的 `extra.zvt[key]`/`extra[key]` → `config.extra.zvt[key]` → `config.extra[key]` → 组件调用方传入的 `fallback`。`setting` 组件（`copy_code`、`math`、`lightbox` 等）按这套多级规则解析，因此祖先分节上写的 `math = false` 对其所有后代页面生效。

### Zola 顶层设置与内置能力边界

以下选项属于 Zola 顶层配置（不在 `[extra]` 中，也不随 `theme.toml` 合并），演示站 `zola.toml` 给出可直接复制的写法：

| 设置 | 作用与说明 |
| ---- | ---- |
| `author` | 站点默认作者。`templates/rss.xml` 仅在页面有 `authors` 或站点有 `author` 时输出 `<author>`；`atom.xml` 与 JSON Feed 的作者回退顺序是页面 `authors` → `config.author` → 站点标题；`seo.html` 的 Article JSON-LD 也读取同一字段。演示站设为 `FreeBSD 中文社区` |
| `feed_filenames` | 订阅文件名同时是模板名，主题提供 `rss.xml`、`atom.xml`（JSON Feed 1.1）。`<head>` 按扩展名选择 `application/rss+xml`、`application/atom+xml` 或 `application/feed+json`；多语言站点需在每个 `[languages.<code>]` 重复 `generate_feeds` 与 `feed_filenames` |
| `[markdown.highlighting] error_on_missing_language` | 建议设为 `true`：出现无对应 giallo 文法的语言标签时直接构建失败，而不是静默降级为纯文本。转换器会把 GitBook 常见但 giallo 没有文法的标签（`pf`、`conf`、`fallback`、`ldif`、`ld`、`dts`、`basic`）映射到 `plain` 或 `vb`，同时以 `label=` 保留原始标签文本 |
| `updated`（页面顶层） | 转换器为带 Git 日期的页面写入顶层 `updated`，供 Zola sitemap 的 `<lastmod>` 与 `atom.xml` 的 `<updated>` 使用；`[extra] updated` 继续供页脚与 JSON-LD 使用（主题优先读 `extra.updated`，再回退 `page.updated`）。分区不支持顶层 `updated` |
| `<!-- more -->` | 放在正文第一段之后：Zola 生成 `page.summary`，三个订阅模板优先发布摘要而非整页 HTML（转换器会自动为带日期的页面插入该标记） |
| `minify_html` / `lazy_async_image` | 建议开启：前者压缩 HTML（主题脚本按 DOM 读值，与压缩兼容），后者为正文 Markdown 图片输出 `loading="lazy" decoding="async"` |
| `<meta name="generator">` | `base.html` 输出 `content="Zola <版本>"`（HTML 标准的 `generator` 元数据），无需配置 |

主题没有资源模板与翻页控件的两个 Zola 内置能力，**请勿在站点配置里启用**：

- **分类（`taxonomies`）**：Zola 本身不内置 `taxonomy_list.html` / `taxonomy_single.html`，主题也没有提供。配置 `taxonomies` 后一旦出现条目，构建会报 `Template taxonomy_single.html not found`（无条目时渲染空分类列表同样缺少模板）。文档站用侧栏、`toc.json` 与面包屑组织内容，不依赖分类。
- **分页（`paginate_by`）**：主题模板不渲染 `paginator` 翻页控件；对分区启用后 Zola 生成的 `/page/1`、`/page/2`… 与分区首页内容重复，自动侧栏还会因 `section.pages` 为空而丢失子项。若将来需要分页，必须同时为分区配置 `exclude_paginated_pages_in_sitemap = "all"` 并补齐主题模板；当前请保持默认关闭。

## 布局

| 选项 | 类型 | 默认值 | 说明 |
| ---- | ---- | ------ | ---- |
| `sidebar_offset` | 字符串 | `content` | 桌面端左栏顶边：`content` 跟随正文列顶边；`nav` 紧贴顶栏下沿并占满剩余高度 |
| `sidebar_render` | 字符串 | `full` | 侧栏渲染范围：`full` 渲染完整导航树（与参考站一致）；`active-chapter` 只展开当前章节与根分组，裁剪非激活分支以缩小数千页大站的 HTML，折叠分组仍可通过标题链接进入 |
| `nav_title_fit` | 字符串 | `column` | 顶栏站名区宽度：`column` 固定为侧栏列宽、超出省略；`content` 按站名内容展开、不截断 |
| `outline_level` | 字符串/数字/数组/布尔 | `deep` | 页内目录层级：`deep`（H2–H6）、单个层级（2–6）、`[min, max]` 或 `false`（完全隐藏右侧大纲与移动端大纲按钮）；页面与分区可覆盖 |
| `outline_strip_numbering` | 布尔 | `true` | 目录标签去掉开头的章节编号（完整标题保留在 `title` 属性）；`false` 原样显示 |
| `font_preload` | 数组 | 五个首屏子集 | 每页预加载的字体子集路径（相对 `static/`）；空数组关闭 |
| `font_preload_extra` | 数组 | `[]` | 每页额外追加的子集编号（如 `[5, 7]`） |

这组选项在 `base.html` 写成 `<html data-sidebar-offset … data-nav-title-fit …>`，样式在 `sass/_sidebar.scss` 与 `sass/_custom.scss` 按属性选择器分支。站点需要布局差异时改这些选项，不要在 `custom_css` 覆盖主题内部类。

## 导航、分类条与社交链接

| 选项 | 类型 | 默认值 | 说明 |
| ---- | ---- | ------ | ---- |
| `nav` | 数组 | `[]` | 顶栏导航，元素为 `{ text, texts, link, items, activeMatch, target, rel, noIcon, subtitle }` |
| `section_nav` | 数组 | `[]` | 顶栏第二行分类导航；非空时 `<html>` 带 `has-section-nav`，顶栏总高度从 64px 变为 64 + 45 = 109px |
| `social_links` | 数组 | `[]` | 右上角社交链接，元素为 `{ icon, link, label }` |

`nav` 的写法：

```toml
[extra]
nav = [
  { text = "简介", texts = { en = "Introduction" }, link = "@/_index.md" },
  {
    text = "指南",
    texts = { en = "Guide" },
    activeMatch = "^/guide/",
    items = [
      { text = "快速开始", texts = { en = "Getting started" }, link = "@/guide/getting-started.md" },
      { text = "部署", texts = { en = "Deployment" }, link = "@/guide/deployment.md" },
    ],
  },
  { text = "GitHub", link = "https://github.com/FreeBSD-Ask/zola-vitepress-theme" },
]
```

- 带 `items` 的条目在桌面端是下拉浮层、移动端是手风琴，空间不足时整组收进 `⋯` 溢出菜单；子项可以再写 `items` 分组。
- `activeMatch` 是相对当前路径的正则；未写时按链接路径精确匹配（忽略末尾斜杠）。`nav.active` 是唯一实现 activeMatch 与精确路径回退的组件，导航栏、下拉、移动端菜单与 `⋯` 菜单共用它。
- `target`/`rel` 覆盖外链默认值（默认 `target="_blank" rel="noopener noreferrer"`）；`noIcon` 隐藏外链图标。
- `texts.<lang>` 提供逐语言标题；`link` 以 `@/` 开头时按 Zola 内部链接解析，当前语言缺译文时回退默认语言，任何语言都不存在时隐藏该条目。允许的链接协议是 `http(s):`、`mailto:`、`tel:`、协议相对路径与站内路径。

`section_nav` 是顶栏第二行的图书分类导航：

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

- 每个分类写 `title`、`activeMatch`（匹配当前路径的正则）与 `items`（书目，含 `text`、`link`、可选 `activeMatch` 与 `subtitle`）；只有一本书的分类可再写顶层 `link`，渲染为直接链接而不是下拉。
- 下拉复用 `.VPFlyout` 的 hover、click、Escape 与点击外部关闭逻辑，不另写脚本；窄屏时分类条可横向滚动（两端按钮使用 `section_scroll_prev` / `section_scroll_next` 文案）。
- 多书构建器会根据 `docs.json` 的 `group` 自动生成这份配置；单书站点也可以手写。
- 顶栏第一行的高度变量 `--vp-nav-bar-height` 恒为 64px，正文、侧栏与右侧目录的顶部偏移用 `--vp-nav-height`（有第二行时为 109px）。

`social_links` 的 `icon` 可以是主题预编译的 Simple Icons 名称（`bilibili`、`discord`、`github`、`gitlab`、`gitee`、`mastodon`、`rss`、`telegram`、`x`、`youtube`），也可以是 `{ svg = "<svg …>" }` 内联图标；内联 SVG 只允许单个闭合的 `<svg>` 根、表现类元素（`path`/`g`/`circle`/`rect` 等）与普通属性，含实体、事件属性、`href`/`src`/`style`/`xlink` 或白名单外标签的值会被拒绝而不输出。

## 文档页脚、404 与站点页脚

| 选项 | 类型 | 默认值 | 说明 |
| ---- | ---- | ------ | ---- |
| `edit_link_pattern` | 字符串 | 空 | 编辑链接模板，`:path` 会替换为页面路径；多书站点按页写入的 `[extra] edit_link` 优先 |
| `edit_link_text` | 字符串 | `Edit this page on GitHub` | 编辑链接文字 |
| `last_updated_text` | 字符串 | `Last updated:` | “最后更新于”前缀 |
| `last_updated_date_style` | 字符串 | `full` | `Intl.DateTimeFormat` 的 `dateStyle`（`full`/`long`/`medium`/`short`/`none`），或 `relative` 显示相对时间 |
| `last_updated_time_style` | 字符串 | `full` | `Intl.DateTimeFormat` 的 `timeStyle`（`none` 只显示日期） |
| `last_updated_locale` | 字符串 | 空 | 强制时间戳语言；留空使用浏览器语言 |
| `prev_text` / `next_text` | 字符串 | `Previous` / `Next` | 翻页卡片的前后页标签 |
| `not_found.code` | 字符串 | `404` | 404 页面顶部代码 |
| `not_found.title` | 字符串 | 空 | 404 页面标题；空则回退 i18n 键 `not_found_title` |
| `not_found.quote` | 字符串 | 空 | 404 页面引文；站点可在自己的配置里写入口吻文案 |
| `not_found.link_text` | 字符串 | 空 | 404 页面返回链接文字；空则回退 i18n 键 `not_found_link_text` |
| `not_found.link` | 字符串 | 空 | 返回链接地址；空则指向站点首页 |
| `not_found.link_label` | 字符串 | 空 | 返回链接的 `aria-label` 补充说明 |
| `footer.message` | 字符串 | 空 | 站点页脚说明；首页与文档页（含带侧栏的页面）都渲染，404 不显示 |
| `footer.copyright` | 字符串 | 空 | 站点页脚版权行 |
| `footer.logo` | 字符串 | 空 | 页脚 Logo 的 `static/` 相对路径（站内资源路径校验） |
| `footer.logo_alt` | 字符串 | 空 | 页脚 Logo 的替代文字 |

页面可用 front matter 的 `[extra] footer = false` 关闭站点页脚；多书站点按页写入的 `[extra] edit_link`（绝对地址）优先于 `edit_link_pattern`，并同样经过危险协议过滤。上一页/下一页来自转换器写入的 `extra.prev` / `extra.next`（按 `SUMMARY.md` 顺序）；手写站点不写这两个字段时只渲染编辑链接与更新时间。

```toml
[extra.footer]
message = "用 Zola 构建的文档主题演示站"
copyright = "© 2026 FreeBSD 中文社区 · BSD-2-Clause"
logo = "logo.svg"
logo_alt = "Zola 文档主题"
```

## 界面文案

顶层选项给出**中性英文默认值**，任何未提供翻译的语言都回落到英文；主题同时附带完整的 `[extra.i18n.en]` 与 `[extra.i18n.zh-CN]` 两份文案，Zola 会与站点配置递归合并，站点只需覆盖想改的键。查找顺序是 `extra.i18n.<lang>.<key>` → `extra.<key>` → 模板内置默认表；新增文案键必须同时更新 `templates/components/i18n.html` 的默认表。

| 键 | 默认值（英文） |
| ---- | ---- |
| `nav_menu_label` | `Main Navigation` |
| `nav_screen_menu_label` | `Navigation menu` |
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
| `section_scroll_prev` | `Scroll backward` |
| `section_scroll_next` | `Scroll forward` |
| `lang_menu_label` | `Languages` |
| `search_label` | `Search` |
| `search_prompt` | `Ask or search…` |
| `search_placeholder` | `Search docs` |
| `search_empty_text` | `No results found` |
| `search_loading_text` | `Searching…` |
| `search_heading` | {% raw %}`Total: {{searchResult}} search results`{% endraw %} |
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

外观按钮的分隔符取 `appearance_label_separator`（中文可写成 `：`）；搜索索引缺失提示取 `search_index_missing`；404 页的 `title`/`link_text` 留空时回退 `not_found_title` / `not_found_link_text`。标题锚点的 `aria-label` 由 Zola 用独立上下文渲染 `templates/anchor-link.html`，该模板无法读取 `config.extra`，需要本地化时由站点覆写这个模板。

主题仓库自身用 `cargo run -p xtask -- check-ui-strings` 校验 `theme.toml` 的英文/中文表、`i18n.html` 默认表与演示站 `zola.toml` 的键集一致。

## 多语言

```toml
default_language = "zh-CN"

[languages.en]
title = "My docs (EN)"
description = "English description"
[languages.en.translations]
language_name = "English"

[extra.language_names]
"zh-CN" = "简体中文"
en = "English"
```

- 语言代码即 `<html lang>`，也是翻译文件的后缀（`page.en.md`、`_index.en.md`）。
- Zola 不把当前语言自己的 `[translations]` 表暴露给模板，所以当前语言的显示名必须写在 `extra.language_names`；其他语言优先用 `extra.language_names`，缺失时用该语言的 `[languages.<code>.translations] language_name`，再退到语言代码。
- 只要配置了 `[languages]`，语言切换器就会出现在导航栏（浮层）、移动端抽屉（折叠面板）与 `⋯` 菜单（分组）三处；目标页面有译文时直接链接译文，否则回到该语言首页，连首页也不存在时省略该语言。
- 逐语言界面文案放 `extra.i18n.<lang>`；侧栏 `toc.json` 的 `titles.<lang>` 提供逐语言标题，`toc.<lang>.json` 提供整份译文侧栏。演示站的英文首页、快速开始与部署页面见[多语言](@/showcase/i18n.md)。

## 功能开关

| 选项 | 类型 | 默认值 | 说明 |
| ---- | ---- | ------ | ---- |
| `math` | 布尔 | `true` | 是否启用 MathJax；页面/分区 `[extra] math = false/true` 可覆盖，正文检测到公式分隔符才加载 |
| `lightbox` | 布尔 | `true` | 是否启用图片缩放（medium-zoom）；页面/分区可覆盖；链接图片不接管，`data-no-zoom` 可单独关闭 |
| `copy_code` | 布尔 | `true` | 是否为代码块追加复制按钮；页面/分区可覆盖。按钮是常驻文字按钮，文案取 `copy_code_label` / `copied_label`，与语言标签同在代码块右上角（语言标签在按钮左侧）；复制成功会写入 `role="status"` 的 live region 供读屏播报 |
| `integrity` | 布尔 | `true` | 为本地 CSS/JS 输出 SRI（sha384）与 `crossorigin`；CDN 或代理会改写资源时设为 `false` |
| `pagefind` | 布尔 | `false` | 是否渲染搜索界面；启用后需在 `zola build` 之后运行 `pagefind_extended --site public` |
| `pagefind_branding` | 布尔 | `true` | 搜索弹窗页脚是否显示 Pagefind 署名链接；`false` 仅保留快捷键提示 |
| `analytics_google` | 字符串 | 空 | Google Analytics 的 `G-` id；空则不加载 |
| `analytics_google_loader` | 字符串 | 空 | gtag 加载脚本的 id；空则同 `analytics_google` |

设置优先级：`math`、`lightbox`、`copy_code`、`outline_level` 支持三级覆盖——当前页面 front matter 的 `[extra]` → 最近的父 section 的 `[extra]` → 站点 `zola.toml` 的 `[extra]` → `theme.toml` 默认值。

正文里 `alt` 非空、不位于链接内的独立图片会以 `alt` 生成 `figcaption`（包在 `figure.vp-figure` 中）。个别图片不需要题注时，在 Markdown 的图片属性里加 `data-no-caption`。

## 侧栏来源

侧栏优先读取 `toc.json`/`toc.<lang>.json`，保留 `SUMMARY.md` 的顺序、标题和外部链接；没有 `toc.json` 时，主题会从 `content/_index.md` 的 section 树自动生成侧栏：根页面一组的标题取 `sidebar_menu_label`，每个 `_index.md` 成为分组，页面按 `weight` 排序。因此普通 Zola 文档站不跑转换器也能得到可用的侧栏；需要完全自定义顺序时再提供 `toc.json`。`toc.json` 的字段、折叠与分组入口见[侧栏与 toc.json](@/reference/toc.md)。

## 图片组件与 Badge

Markdown 图片保持原样（与参考站一致，eager 加载）。需要尺寸、懒加载或图注时，在允许内容模板化的站点里使用 `image` 组件：

{% raw %}

```markdown
{{< image src="logo.svg" alt="主题 Logo" caption="图 1：主题 Logo" />}}
```

{% endraw %}

组件会按“页面同目录资源 → `static/`”解析路径，用 `get_image_metadata` 写入 `width`/`height`，并追加 `loading="lazy" decoding="async"`。`zoom=false` 可退出 medium-zoom，`class` 可加自定义类。注意：`gitbook2zola` 生成的站点默认设置 `skip_content_templating = ["**/*.md"]`，书稿里的组件调用不会被求值；这类站点应继续使用 Markdown 图片，或去掉该配置并自行处理内容中的 {% raw %}`{{`{% endraw %}。

内容启用 Tera 渲染时（未设置 `skip_content_templating` 排除该页面）还可以使用 Badge：

{% raw %}

```markdown
{{< badge text="新" type="tip" />}}
```

{% endraw %}

类型为 `tip`、`info`、`warning`、`danger`，外观见[内容与组件](@/showcase/content.md#badge)。

## 字体

`zh-CN` 页面的正文字体栈以霞鹜文楷屏幕阅读版（`LXGW WenKai GB Screen`）打头，其后是 `Inter Core` 与系统 CJK 字体；代码使用霞鹜文楷等宽版。粗体沿用正文字体栈（霞鹜文楷只有一个字重，浏览器会合成粗体）。`ja`、`ko` 页面使用 VitePress 2 的默认语言字体栈。

如需让西文优先使用 Inter、仅中文落到霞鹜文楷，可在站点自己的 `sass/` 中覆盖：

```scss
[lang]:where(:lang(zh)) {
  --vp-font-family-base: "Inter Core", "LXGW WenKai GB Screen", "PingFang SC", "Microsoft YaHei", sans-serif;
}
```

字体文件与 `static/css/fonts.css` 可用 `cargo run -p xtask -- build-fonts`（在 `tools/` 下）重新生成；Noto Sans SC 不再随主题分发。首屏只预加载 `font_preload` 列出的 5 个子集，其余 254 个子集按 `unicode-range` 按需加载。

## 搜索

搜索界面由 Pagefind 提供，索引在 `zola build` 之后生成：

```sh
zola build
pagefind_extended --site public
```

`pagefind_extended` 使用官方发布的独立二进制，从 [Pagefind 发布页](https://github.com/Pagefind/pagefind/releases) 下载文件名带 `pagefind_extended-` 前缀的压缩包并解压到 `PATH` 即可，不需要 Node.js 或 Bun。中文、日文、泰文必须使用扩展版，标准版不会切分没有空格的文本；仓库的 `scripts/install-pagefind.sh` 会按平台安装扩展版并校验 SHA-256。

Pagefind 按 `<html lang>` 分别建索引，浏览器端也只搜索当前语言；中文/日文/泰文查询在客户端额外取 25 个候选，按精确短语、标题/小节命中与页面长度重排，英文等以空格分词的语言保持原顺序。细节见[搜索](@/showcase/search.md)。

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

## 安全约定

- 本地 `main.css`、`fonts.css`、`theme.js`、`search.js`、`medium-zoom` 与 `custom_css` 默认带 `integrity`（sha384）与 `crossorigin`；`integrity = false` 仅用于 CDN/代理会改写资源的部署。
- 主题不使用运行时第三方 CDN；MathJax、Pagefind 与 medium-zoom 均随主题分发。Google Analytics 仅在配置 `analytics_google` 后加载。
- 输出默认依赖 Tera 自动转义；`innerHTML` 只出现在 Pagefind 摘要渲染处，并先经过白名单清洗（只保留无属性的 `<mark>`）。
- 可点击的配置 URL 只允许 `http(s):`、`mailto:`、`tel:`、协议相对路径与站内路径；转换器与多书构建器拒绝逃出源目录/输出目录的路径。
- 转换器默认以严格模式清洗正文原始 HTML（`--html strict`，白名单标签与属性）；导入的书稿仍应视为可信内容（Zola 会渲染 Markdown 中的原始 HTML）。
- 主题自带四份安全响应头变体：`static/_headers`（严格默认）、`static/_headers.pagefind`（放行 Pagefind 的 WebAssembly 与 Web Worker）、`static/_headers.analytics`（放行 Google Analytics 的脚本与上报域）与 `static/_headers.pagefind.analytics`（两者合并），覆盖 Cloudflare Pages / Netlify 识别的 HSTS、X-Content-Type-Options、X-Frame-Options、Referrer-Policy、Permissions-Policy 与 CSP。`script-src` 一律不含 `'unsafe-inline'`：主题全部脚本（含外观初始化、MathJax 配置、GA 初始化）已外置为带 SRI 的静态文件，仅保留非执行的 `application/ld+json` 数据块；`img-src` 为 `'self' data: https:`，允许外部 https 图片（站点 Logo、hero、og:image 等）。构建脚本直接检查构建产物 HTML（是否引用 `js/search.js`、是否加载 `googletagmanager.com/gtag/js`）选择变体并删除其余模板，与 TOML 写法无关；`pagefind.yml` 仍可作为显式触发。`cargo xtask check-headers` 校验四份变体只各自多出声明的来源且禁止 `script-src` 出现 `'unsafe-inline'`。

### Vercel 集成

主题提供两个脚本供任意静态部署使用：`scripts/vercel-install.sh` 与 `scripts/vercel-build.sh` 从 `<site>/zola.toml` 的 `theme` 字段解析主题目录（不硬编码主题目录名），安装固定版本 Zola/Pagefind 并调用 `build-site.sh`。`vercel-build.sh` 在预览部署（`VERCEL_ENV != production`）时用官方变量 `VERCEL_BRANCH_URL`（回退 `VERCEL_URL`）拼 `https://` 覆写 `base_url`，生产部署保留 `zola.toml` 配置值。Vercel 的 `vercel.json` 由 `cargo xtask gen-vercel-json` 生成（安全头与 CSP 从 `_headers.pagefind.analytics` 派生；`--site-dir` 指定生成站点目录，`--redirects <json 数组文件>` 注入站点重定向），聚合站的 `deploy-multidoc.yml` 发布阶段会重新运行生成器并把两个 shim 复制到部署分支根，防止配置漂移。
