+++
title = "内容与组件"
description = "演示 Markdown 排版、GitHub 提示块、表格、脚注、代码块行号与复制、Badge、图片组件、medium-zoom 与 MathJax。"
date = 2026-12-22
weight = 2
[extra]
nav_key = "showcase/content"
edit_path = "showcase/content.md"
+++

# 内容与组件

这一页把主题支持的内容形态集中放在一起：Markdown 基础排版、GitHub 提示块、表格与任务列表、脚注、代码块、Badge、图片组件与数学公式。

<!-- more -->

## 标题与段落

正文段落会自动首行缩进两个字符。标题使用与参考站一致的纯色，标题右侧出现锚点链接；锚点由 Zola 的 `insert_anchor_links = "right"` 生成，`templates/anchor-link.html` 负责标记。

二级标题下可以继续写三级与四级标题，右侧大纲会按 `outline_level` 逐级列出。段落里可以混排 **加粗**、*斜体*、~~删除线~~、`行内代码` 与[内部链接](@/guide/configuration.md)。

## 列表与任务

- 无序列表第一项
- 第二项，包含 **加粗**、*斜体* 与 `行内代码`
- 第三项，嵌套列表：
  - 子项 A
  - 子项 B

1. 有序列表第一项
2. 有序列表第二项
3. 有序列表第三项

- [x] 已完成的任务
- [ ] 未完成的任务

## 提示块与表格 {#alerts}

GitHub 风格的提示块由 `[markdown] github_alerts = true` 开启，渲染为带色彩的卡片：

> [!NOTE]
> 普通说明：补充上下文，不打断阅读。

> [!TIP]
> 技巧：把最常用的配置放在最前面。

> [!IMPORTANT]
> 重要：升级前先阅读变更记录。

> [!WARNING]
> 警告：删除生成目录前确认路径。

> [!CAUTION]
> 注意：不要手工修改生成的 `sass/vendor/` 与字体文件。

普通引用块与嵌套引用同样支持：

> 一层引用。
>
> > 二层引用。

表格支持对齐与行内标记：

| 语法 | 说明 | 示例 |
| :--- | :---: | ---: |
| `**加粗**` | 强调 | 100 |
| `` `代码` `` | 行内代码 | 200 |
| `[文字](链接)` | 链接 | 300 |

窄屏下宽表格会横向滚动，容器两侧出现渐隐提示，并使用 `table_scroll_label` 作为可访问名称。

## 代码块 {#code}

代码块直接使用 Zola 的 `pre.giallo` 结构，行号由 CSS 计数器生成，横向滚动时固定在左侧；右上角的“复制 / 已复制”按钮由 `static/js/theme.js` 追加，长行横向滚动时按钮仍然贴在代码块边框内侧。

```sh,label=sh
# 安装依赖并构建站点
INSTALL_DIR="$PWD/.local/bin" bash themes/zola-vitepress-theme/scripts/install-pagefind.sh
export PATH="$PWD/.local/bin:$PATH"
zola check --skip-external-links
zola build
pagefind_extended --site public
```

```js
// 长行用来演示横向滚动：复制按钮不会跟着代码滚走，仍然停在右上角。
const configuration = { baseUrl: "https://docs.bsdcn.org/zola-vitepress-theme/", language: "zh-CN", search: { engine: "pagefind", extended: true } };
export function describe(settings) {
  return `${settings.language} · ${settings.search.engine} · ${settings.baseUrl}`;
}
```

```toml
[markdown.highlighting]
style = "inline"
light_theme = "github-light-high-contrast"
dark_theme = "github-dark-high-contrast"
add_color_scheme = false
data_attr_position = "pre"
```

## Badge {#badge}

内容启用 Tera 渲染时（演示站没有设置 `skip_content_templating`）可以使用 Badge 组件。类型为 `tip`、`info`、`warning`、`danger`：

- 技巧类：{{< badge text="新" type="tip" />}}
- 信息类：{{< badge text="实验" type="info" />}}
- 警告类：{{< badge text="注意" type="warning" />}}
- 危险类：{{< badge text="已弃用" type="danger" />}}

用法：

{% raw %}

```markdown
{{< badge text="新" type="tip" />}}
```

{% endraw %}

> **提示**
>
> `gitbook2zola` 生成的站点默认设置 `skip_content_templating = ["**/*.md"]`，书稿里的 Badge 调用不会被求值；这类站点应继续使用纯 Markdown，或去掉该配置并自行处理内容中的 {% raw %}`{{`{% endraw %}。

## 图片与图注 {#images}

图片默认 eager 加载，`alt` 非空且不位于链接内时自动生成图注，点击图片通过 medium-zoom 放大。下面用 `image` 组件并关闭懒加载，保证子路径部署下资源路径随 `base_url` 解析：

{{< image src="logo.svg" alt="主题 Logo" lazy={false} />}}

需要显式尺寸、懒加载、图注或自定义类时，使用 `image` 组件。组件按“页面同目录资源 → `static/`”解析路径，用 `get_image_metadata` 写入 `width`/`height`：

{{< image src="logo.svg" alt="Zola 文档主题 Logo" caption="图 1：由 image 组件渲染的主题 Logo，带尺寸、懒加载与图注" class="demo-image" />}}

用法（`zoom={false}` 可退出 medium-zoom，`lazy={false}` 关闭懒加载；组件参数里的布尔值要写成 `{false}` 表达式）：

{% raw %}

```markdown
{{< image src="logo.svg" alt="Zola 文档主题 Logo" caption="图 1：主题 Logo" />}}
```

{% endraw %}

## 数学公式 {#math}

行内公式写在美元符号之间，例如 $E = mc^2$ 与 $\sum_{i=1}^{n} i = \frac{n(n+1)}{2}$，会跟随正文排版。

块级公式使用两个美元符号，单独成段：

$$
\mathrm{Attention}(Q, K, V) = \mathrm{softmax}\left(\frac{Q K^\top}{\sqrt{d_k}}\right) V
$$

矩阵与多行公式同样支持：

<div class="math math-display">$$
\begin{bmatrix} a & b \\ c & d \end{bmatrix}
\begin{bmatrix} x \\ y \end{bmatrix}
=
\begin{bmatrix} ax + by \\ cx + dy \end{bmatrix}
$$</div>

> **注意**
>
> MathJax 只在正文检测到公式分隔符时加载，并且先剔除 `<pre>` 与 `<code>`，所以代码块里的 shell 提示符 `$` 不会触发加载。数学字体与扩展随主题本地分发，`loader.paths.fonts` 指向 `static/js/mathjax/fonts`。

## 脚注与链接

脚注示例[^1]，外链示例 [Zola](https://www.getzola.org/) 会自动带上 `target="_blank"` 与 `rel="noopener noreferrer"`。

[^1]: 脚注会移到底部，返回按钮使用 🔼。
