+++
title = "快速开始"
description = "安装 Zola、以子模块方式引入主题（指定 main 分支）、启用主题并生成本地预览与生产构建。"
date = 2026-12-05
weight = 1
[extra]
nav_key = "guide/getting-started"
edit_path = "guide/getting-started.md"
+++

# 快速开始

这一页把一个普通的 Zola 站点接上本主题：添加子模块、写最小的 `zola.toml`、本地预览、生产构建。如果你的书稿是 GitBook 项目（`SUMMARY.md`），也可以完全不安装主题，直接使用[可复用部署工作流](@/guide/deployment.md#deploy-pages)。

<!-- more -->

## 环境要求

| 依赖 | 版本 | 说明 |
| ---- | ---- | ---- |
| Zola | 0.23.6 或更高 | 模板使用 Tera 2.4 的组件隐式参数，`theme.toml` 的 `min_version` 即此下限 |
| Pagefind | 1.x 扩展版 | 只有启用搜索时才需要；中文、日文、泰文必须用 `pagefind_extended` |
| Rust | 可选 | 只有从源码编译转换器或主题工具链时才需要；普通使用与部署都不需要 |

不需要 Node.js、Bun 或 Python：主题没有打包步骤，样式由 Zola 编译 Sass，脚本是原生 ES2020，字体、MathJax 与 Pagefind 运行时都在仓库内。

## 1. 添加主题子模块（指定 main 分支）

在站点仓库根目录执行：

```sh
git submodule add -b main https://github.com/FreeBSD-Ask/zola-vitepress-theme.git themes/zola-vitepress-theme
```

`-b main` 会在 `.gitmodules` 里写入 `branch = main`：

```ini
[submodule "themes/zola-vitepress-theme"]
	path = themes/zola-vitepress-theme
	url = https://github.com/FreeBSD-Ask/zola-vitepress-theme.git
	branch = main
```

这一步不能省。没有 `branch = main` 时，`.gitmodules` 不记录跟踪分支：`git submodule update --remote` 只能猜远端默认分支，多书聚合工作流的同步步骤也会因此回退到 `origin/HEAD`。主题默认分支当前就是 `main`，但显式写上以后，远端默认分支调整、镜像仓库或需要同时跟踪多条分支时都不会悄悄跟错；同步脚本与 `git submodule update --remote` 的行为也保持一致。

已有子模块没有写分支时，用下面的命令补上（会把改动写进 `.gitmodules`，记得一并提交）：

```sh
git submodule set-branch -b main themes/zola-vitepress-theme
```

需要锁定某个发布版本时，可以在子模块里检出标签对应的提交（例如 `git -C themes/zola-vitepress-theme checkout v1.3.0`）并提交指针；工作流方式部署则把可复用工作流的引用固定到发布提交 SHA，需要临时更换主题修订时再用 `theme-ref` 输入，详见[部署](@/guide/deployment.md#versions)。

## 2. 在 `zola.toml` 中启用主题

最小配置如下，可以整段复制：

```toml
base_url = "https://example.com"
title = "我的文档"
theme = "zola-vitepress-theme"
# 主题的 sass/ 由 Zola 无条件编译；站点的 compile_sass 只控制站点自己的 sass/。
compile_sass = false
default_language = "zh-CN"

# 代码块使用 Zola 原生 pre.giallo 结构，主题用 CSS 补齐外观；
# 明暗配色跟随站点开关，这四项与主题配套。
[markdown.highlighting]
style = "inline"
light_theme = "github-light-high-contrast"
dark_theme = "github-dark-high-contrast"
add_color_scheme = false
data_attr_position = "pre"
```

主题的字体、脚本与样式位于 `themes/zola-vitepress-theme/static/` 与 `sass/`，Zola 会从主题目录自动加载，不需要手工复制。`theme.toml` 的 `[extra]` 会与站点 `[extra]` 递归合并，站点只写想覆盖的键；全部可调项见[站点配置](@/guide/configuration.md)。

## 3. 本地预览

```sh
zola serve
```

`zola serve` 会实时重载模板与内容。搜索框需要 Pagefind 索引，开发服务器下不会生成索引，搜索界面会提示索引尚未构建；生产构建后再验证搜索即可。

## 4. 生产构建与搜索索引

```sh
zola build
pagefind_extended --site public
```

仓库的 `scripts/build-site.sh` 把这两步、任意深度每一份 `rss.xml`/`feed.xml` 到 `feed.rss` 的兼容别名复制（含各语言子目录与分区 feed）以及 Pagefind 调用合在一起，站点目录作为第一个参数传入（`FEED_RSS_ALIAS=0` 可关闭别名副本）：

```sh
sh themes/zola-vitepress-theme/scripts/build-site.sh .
```

脚本只调用 `zola` 与 `pagefind_extended`（找不到扩展版时回退 `pagefind` 并告警）。Pagefind 扩展版可用主题仓库的安装脚本获取并校验 SHA-256：

```sh
INSTALL_DIR="$PWD/.local/bin" bash themes/zola-vitepress-theme/scripts/install-pagefind.sh
export PATH="$PWD/.local/bin:$PATH"
```

> **为什么必须用扩展版**
>
> 标准版 Pagefind 只在空格处分词，整段汉字会被索引成一个巨型词，中文查询会召回整页并高亮一大片。扩展版自带中文、日文、泰文分词，`scripts/install-pagefind.sh` 默认下载的就是它。

## 下一步

- 逐项配置品牌、导航、页脚、多语言与功能开关：[站点配置](@/guide/configuration.md)
- 用可复用工作流或复合 Action 自动部署：[部署](@/guide/deployment.md)
- 逐项查看能力演示与可复制的配置：[能力总览](@/showcase/_index.md)
- 导入 GitBook 书稿：[从 GitBook 迁移](@/guide/gitbook.md)
