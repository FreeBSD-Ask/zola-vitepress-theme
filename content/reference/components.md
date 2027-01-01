+++
title = "组件"
description = "主题的 Tera 2 组件：badge、image、setting、nav、i18n、seo、appearance 等的参数、调用方式与覆写方法。"
date = 2026-12-22
weight = 2
[extra]
nav_key = "reference/components"
edit_path = "reference/components.md"
+++

# 组件

Zola 0.23 的模板引擎是 Tera 2.4：宏与 {% raw %}`{% import %}`{% endraw %} 已删除，可复用的标记一律写成全局组件 {% raw %}`{% component name(args) %}…{% endcomponent name %}`{% endraw %}，调用方式是 {% raw %}`{{<name args />}}`{% endraw %} 或 {% raw %}`{% <name> %}body{% </name> %}`{% endraw %}。组件是封闭且卫生的：只能访问显式参数；需要 `config`、`lang` 时在参数表声明 `@config`、`@lang` 隐式参数。

<!-- more -->

主题的组件都在 `templates/components/` 下，站点可以在自己的 `templates/components/` 里放同名文件覆写（Zola 先加载站点模板，再回退主题模板）。

## 内容里可直接用的组件

### badge

{% raw %}

```markdown
{{< badge text="新" type="tip" />}}
```

{% endraw %}

| 参数 | 类型 | 默认值 | 说明 |
| ---- | ---- | ------ | ---- |
| `text` | 字符串 | 必填 | 徽章文字 |
| `type` | 字符串 | `tip` | `tip`、`info`、`warning`、`danger` |

只在页面参与 Tera 内容渲染时生效（未设置 `skip_content_templating` 排除该页面）。外观与示例见[内容与组件](@/showcase/content.md#badge)。

### image

{% raw %}

```markdown
{{< image src="diagram.png" alt="架构图" caption="图 1：架构" class="my-figure" lazy={true} zoom={true} />}}
```

{% endraw %}

| 参数 | 类型 | 默认值 | 说明 |
| ---- | ---- | ------ | ---- |
| `src` | 字符串 | 必填 | 相对页面目录、`static/` 或绝对 URL |
| `alt` | 字符串 | 空 | 替代文字 |
| `caption` | 字符串 | 空 | 非空时包在 `<figure>` 里并输出 `<figcaption>` |
| `class` | 字符串 | 空 | 追加到 `<figure>`（有 caption）或 `<img>`（无 caption） |
| `lazy` | 布尔 | `true` | 输出 `loading="lazy" decoding="async"` |
| `zoom` | 布尔 | `true` | `false` 时输出 `data-no-zoom` 退出 medium-zoom |
| `@page` | 隐式 | — | 用于把相对路径解析到页面同目录 |

组件用 `get_image_metadata` 写入 `width`/`height`（取不到元数据时省略这两个属性），避免图片加载前的布局偏移。相对路径先按页面所在目录解析为站内资源；当该文件出现在 `page.assets`（同置资源，colocated assets）时改用 `get_url(path="@/…")` 解析，因此在 `index.md` 上设置自定义 `slug` 或多层嵌套页面也能得到正确 URL。只有真实 http(s)、协议相对与 `data:image/` 地址原样输出；根相对 `/…` 路径直接按静态资源解析。`lazy` 默认 `true`（`loading="lazy" decoding="async"`）；普通 Markdown 图片的懒加载由 Zola 的 `[markdown] lazy_async_image` 控制。

## 主题内部组件

这些组件主要给模板覆写与主题开发使用；下表按源码里的实际签名列出（默认值省略不写）：

| 组件 | 签名 | 作用 |
| ---- | ---- | ---- |
| `i18n`（调用名 `t`） | `t(key: string, @config, @lang)` | 界面文案查找：`extra.i18n.<lang>.<key>` → `extra.<key>` → 内置默认表 |
| `setting` | `setting(key: string, fallback, @config, @lang, @page = {}, @section = {})` | 解析 page/section 所在 `extra` → 逐级全部祖先 section（最近父节先查）→ `config.extra`（每层先 `zvt` 子表再扁平键）→ 调用方 `fallback`；`fallback` 无类型限制，可传布尔、数字或字符串 |
| `seo` | `seo(@config, @lang, @page = {}, @section = {}, current_url = "", is_404 = false)` | Open Graph、Twitter Card、`hreflang`、JSON-LD 与 404 的 `noindex` |
| `nav.href` | `nav.href(link: string, @config, @lang)` | 解析 `@/` 内部链接（按语言回退）、外链与站内路径，拒绝不安全协议 |
| `nav.label` | `nav.label(item, @config, @lang)` | 导航条目的显示文案（`texts.<lang>` 回退 `text`） |
| `nav.active` | `nav.active(item, current_path, @config, @lang)` | 唯一实现 `activeMatch` 与精确路径回退的判定组件 |
| `nav.item` | `nav.item(item, place, current_path = "", index = 0, @config, @lang)` | 渲染一个导航条目；`place` 为 `bar`/`screen`/`menu`/`submenu`/`section`/`screen-sub` |
| `nav.children` | `nav.children(items, place, current_path = "", index = 0, @config, @lang)` | 递归渲染子项 |
| `nav.group_bar` / `group_screen` / `group_menu` | `(item, current_path = "", index = 0, @config, @lang)` | 下拉/手风琴/溢出菜单里的分组包装，三种形态各自独立 |
| `nav.icon` | `nav.icon(social: map)` | Simple Icons 名称或校验过的内联 `<svg>` |
| `nav.social_list` | `nav.social_list(links: array, extra_class: string = "", cluster: bool = false, @config, @lang)` | 社交链接列表 |
| `lang.label` | `lang.label(code: string, @config)` | 语言显示名（`extra.language_names` → 该语言 `language_name` → 代码） |
| `lang.item` | `lang.item(code: string, translations: array, place: string, @config, @lang)` | 单个语言链接 |
| `lang.flyout` / `lang.menu` / `lang.screen` | `(translations: array, @config, @lang)` | 语言切换器的三种形态 |
| `appearance.switch` | `appearance.switch(@config, @lang)` | 顶栏三态外观菜单 |
| `appearance.row` | `appearance.row(kind: string, id: string, @config, @lang)` | 移动端分段按钮组 |
| `appearance.option` | `appearance.option(value: string, place: string, @config, @lang)` | 单个外观选项 |
| `sidebar.group` / `sidebar.items` / `sidebar.item` | `(group/items/item, depth, nav_key, nav_key_bare = "", @config, @lang)` | 按 `toc.json` 渲染侧栏 |
| `sidebar.auto_root` | `auto_root(root: map, nav_key: string, nav_key_bare: string = "", @config, @lang)` | 自动侧栏根：根页面组 + 子分节递归（无 `depth`） |
| `sidebar.auto_group` / `auto_section` | `(section_path: string, depth: integer, nav_key: string, nav_key_bare: string = "", @config, @lang)` | 自动侧栏的分组与嵌套分节 |
| `sidebar.auto_items` | `auto_items(section: map, depth: integer, nav_key: string, nav_key_bare: string = "", @config, @lang)` | 递归渲染一个分节的页面与子分节 |
| `sidebar.auto_page` | `auto_page(page: map, depth: integer, nav_key: string, nav_key_bare: string = "", @lang)` | 自动侧栏的页面条目 |
| `sidebar.auto_has` | `auto_has(section_path: string, nav_key: string, nav_key_bare: string = "", @lang)` | 递归判断 active trail，group 与 section 自身也参与 active |
| `toc.items` | `toc.items(items: array, min: integer = 2, max: integer = 6, strip: bool = true)` | 按 `outline_level` 过滤并剥离编号的大纲条目 |

组件没有返回值：需要“取值”时用 {% raw %}`{% set value %}{{<component … />}}{% endset %}`{% endraw %} 捕获（`nav.href`、`nav.active`、`setting` 都这样使用）。`templates/anchor-link.html` 由 Zola 以 bare 上下文渲染，只有 `id`/`level`/`lang`，不能在其中调用 `t` 组件；默认输出 `aria-hidden="true" tabindex="-1"` 的装饰性锚点，需要带名称的永久链接时由站点覆写该模板。

## 覆写示例

例如把 Badge 的类名换成站点自己的样式，在站点创建 `templates/components/badge.html`：

{% raw %}

```html
{% component badge(text, type = "tip") %}<span class="VPBadge {{ type }} my-badge">{{ text }}</span>{% endcomponent %}
```

{% endraw %}

覆写 `templates/components/seo.html` 可以改变社交元数据，而不必复制整个 `base.html`。站点级样式建议走 `[extra] custom_css`；需要改主题内部类时优先用主题选项（`sidebar_offset`、`nav_title_fit`、`outline_level` 等）。

## 安全约定

- 输出默认依赖 Tera 自动转义；`| safe` 只允许用于已转义的 feed 值、Zola 渲染好的 `page.content`、模板作者控制的静态 SVG，或已确认安全的 URL。
- 不要把 `config` 或 `extra` 直接插进 `<script>` 字符串；必须嵌入时用 `json_encode`（Zola 注册的过滤器），并转义 `<` 防止提前闭合脚本。
- 可点击的配置 URL 由 `nav.href` 统一按 allowlist 过滤（`http(s):`、`mailto:`、`tel:`、协议相对与站内路径），新增入口沿用同一组件。
