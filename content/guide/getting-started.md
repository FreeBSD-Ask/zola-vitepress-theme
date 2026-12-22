+++
title = "快速开始"
date = 2026-12-05
weight = 1
[extra]
nav_key = "guide/getting-started"
edit_path = "guide/getting-started.md"
+++

# 快速开始

## 安装 Zola

主题要求 Zola 0.23.6 或更高版本（Tera 2 的组件隐式参数）。可以从 [Zola 发布页](https://github.com/getzola/zola/releases) 下载二进制，或使用包管理器安装。

```sh
zola --version
```

## 以主题方式使用

把本仓库放到站点根目录的 `themes/` 下：

```sh
git submodule add https://github.com/FreeBSD-Ask/zola-vitepress-theme themes/zola-vitepress-theme
```

在 `zola.toml` 中启用主题：

```toml
base_url = "https://example.com"
title = "我的文档"
theme = "zola-vitepress-theme"
compile_sass = false # 主题的 Sass 会自动编译
default_language = "zh-CN"

# 代码块的明暗跟随站点开关，需要这两项
[markdown.highlighting]
style = "inline"
light_theme = "github-light"
dark_theme = "github-dark"
add_color_scheme = false
data_attr_position = "pre"
```

主题的字体、脚本与样式位于 `static/` 和 `sass/`，Zola 会从 `themes/zola-vitepress-theme/` 自动加载，无需手工复制。

## 生成本地预览

```sh
zola serve
```

生产构建与搜索索引：

```sh
zola build
pagefind_extended --site public
```

> **注意**
>
> Pagefind 是独立的索引工具，从 [Pagefind 发布页](https://github.com/Pagefind/pagefind/releases) 下载对应平台的压缩包，解压后把 `pagefind_extended`（或它的兼容别名 `pagefind`）放进 `PATH` 即可，不需要 Node.js 或 bun。中文、日文、泰文必须使用扩展版：标准版不切分没有空格的文本，整段汉字会被当成一个词。未开启搜索的站点可以跳过这一步。
>
> 站点若由转换器生成，会自带 `build.sh`，运行 `sh build.sh` 会依次执行 `zola build`、发布 `/feed.rss` 并优先运行 `pagefind_extended`（见[从 GitBook 迁移](@/guide/gitbook.md)）。
