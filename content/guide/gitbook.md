+++
title = "从 GitBook 迁移"
description = "用 gitbook2zola 把 SUMMARY.md 书稿转换为 Zola 站点：目录、链接与资源改写、多语言书与多书聚合。"
date = 2026-12-05
weight = 4
[extra]
nav_key = "guide/gitbook"
edit_path = "guide/gitbook.md"
+++

# 从 GitBook 迁移

GitBook 用 `SUMMARY.md` 描述目录，正文是平铺的 Markdown 文件；Zola 则从内容目录推导章节。`gitbook2zola` 负责在构建时完成这层映射，不修改原书内容。

<!-- more -->

> **提示**
>
> 如果只是想把书稿发布到 GitHub Pages，不必在本地安装转换器：直接使用[可复用工作流 deploy-pages.yml](@/guide/deployment.md#deploy-pages)（调用时固定到发布提交 SHA），它在流水线里完成同样的转换、检查与构建。

## 运行转换器

编译转换器需要 Rust；不想安装 Rust 时用仓库的安装脚本取预编译二进制（校验 SHA-256）：

```sh
INSTALL_DIR="$PWD/.local/bin" bash scripts/install-gitbook2zola.sh
export PATH="$PWD/.local/bin:$PATH"
```

从源码运行：

```sh
cargo run --release --manifest-path tools/Cargo.toml -p gitbook2zola -- build \
  --source ../FreeBSD-Ask \
  --output ../site \
  --base-url https://docs.bsdcn.org \
  --preset presets/freebsd.json \
  --theme-path . \
  --force
```

`--output` 非空时必须显式加 `--force`；即使带 `--force`，也只删除本命令生成的条目（`content/`、`static/`、`toc.json`、`zola.toml`、`build.sh`、`pagefind.yml`），不删 `themes/`。不要把 `--output` 指向仓库根目录、主题目录或任何源码目录。

常用参数：

| 参数 | 说明 |
| ---- | ---- |
| `--source` | GitBook 项目根目录（含 `SUMMARY.md`） |
| `--output` | 生成的 Zola 站点目录 |
| `--base-url` | 站点根 URL |
| `--preset` | JSON 预设，提供标题、导航、社交链接、语言、编辑链接等 |
| `--theme-path` | 主题根目录：读取 `theme.toml` 的 `name` 作为生成配置的主题名，并链接到 `themes/<name>` 便于本地构建 |
| `--lang` | 默认语言码；`auto` 按站点标题自动判断（假名/谚文/汉字/拉丁），预设写了 `default_language` 时以预设为准 |
| `--site-assets` | 站点级静态资源目录；目录内普通文件按相对路径复制到 `static/`，拒绝符号链接；图标名由预设的 `logo`/`favicon` 指定 |
| `--assets referenced` | 只复制被引用的 `.gitbook/assets` 文件 |
| `--config docs.json` | 多书聚合模式：把多本 GitBook 仓库合并成一个站点 |

## 转换内容

- 读取 `SUMMARY.md`，生成 `toc.json` 与页面 `weight`；
- 把 `README.md` 映射为 `_index.md`（Zola 章节）；
- 把相对 `.md` 链接改写为 `@/` 内部链接；
- 把 `.gitbook/assets` 与 `public/` 复制到 `static/`；如果书稿根目录有 `logo.svg`、`favicon.ico`，也一并复制（仅作为书稿资源，不会被提升为站点级图标）；
- 按 VitePress 规则为标题编号，并写入兼容 VitePress 的锚点 ID；
- 给每个代码块追加 `label=<书写的语言>`，让标签显示 `sh` 而不是 Giallo 的 `shellscript`；
- 从 Git 提交时间生成“最后更新于”；
- 按预设生成 `zola.toml`（含明暗高亮、语言与界面文案配置）、`build.sh` 与 `pagefind.yml`。

## 多语言书籍（LANGS.md） {#langs}

GitBook 的多语言书用 `LANGS.md` 列出每种语言所在的目录：

```md
# Languages

* [简体中文](zh/)
* [English](en/)
```

每个目录各有自己的 `SUMMARY.md`。转换器会自动识别这种结构：

- 默认语言的页面落在根路径，其余语言的同名页写成 Zola 译文文件（`page.<lang>.md`），章节索引写成 `_index.<lang>.md`；
- 每种语言生成自己的侧栏文件 `toc.<lang>.json`（结构与 `SUMMARY.md` 一致，缺译文的条目不会出现在该语言），主题优先读取本地化文件、找不到时回退 `toc.json`；通用 `toc.json` 的 `titles` 也保留各语言标题；
- 语言切换器的显示名来自 `LANGS.md` 的链接文字，写入 `[extra.language_names]`；
- 默认语言用预设中的 `default_language` 指定（须与目录名一致），未指定时取 `LANGS.md` 的第一项。

## 预设

`presets/freebsd.json` 对应 FreeBSD 中文社区的 VitePress 配置，可用的键包括：

| 键 | 说明 |
| ---- | ---- |
| `title`、`description` | 顶层站点标题与描述 |
| `default_language` | 默认语言代码（写入顶层配置） |
| `site_title`、`logo`、`logo_width`、`logo_height`、`favicon`、`feed_url` | 品牌与 RSS |
| `nav`、`social_links`、`outline_level` | 导航与布局 |
| 界面文案键（`outline_label`、`search_*`、`prev_text` 等） | 见“站点配置”的完整列表 |
| `not_found` | 404 页面文案表 |
| `edit_link_pattern`、`edit_link_text` | 文档页脚 |
| `math`、`lightbox`、`pagefind` | 功能开关 |
| `language_names`、`i18n` | 语言切换器的显示名与逐语言文案 |

预设只描述站点形态，不保存统计 ID：`analytics_google` 与 `analytics_google_loader` 由聚合站站点配置（多书模式，写到根 `zola.toml`）或单书输出的 `zola.toml` 提供，避免把某次部署的统计配置固化进仓库。

## 构建

生成的站点自带 `build.sh`：

```sh
sh build.sh
```

`build.sh` 是主题仓库 `scripts/build-site.sh` 的逐字副本：依次执行 `zola build`、用不限深度的 `find` 为输出树里每一份 `rss.xml` 生成同目录 `feed.rss` 与（尚不存在时）`feed.xml` 兼容副本、为每份历史 `feed.xml` 补齐 `feed.rss`（Zola 的模板加载器只接受 `html/xml/md/txt/json/ics` 扩展名，无法直接输出 `feed.rss`；默认语言的 feed 在站点根，其他语言在 `<lang>/`，任意分区的 feed 同样处理），并优先用 `pagefind_extended`（缺失时回退标准版并告警）执行 `--site public` 生成搜索索引。脚本只依赖 `zola` 与 `pagefind` 两个可执行文件，不需要 Node.js 或 bun；中文搜索的 `pagefind_extended` 可用主题仓库的 `scripts/install-pagefind.sh` 安装。

## 已知差异

- Zola 页面 URL 带尾部斜杠，VitePress 的 `cleanUrls` 不带；由托管平台或反向代理补 `try_files` 即可。
- Zola 的 TOML 前言与摘要需要转换器补写；原文 Markdown 中的 VitePress 专属语法（如 `::: tip` 容器）需改写为 GitHub 提示块。
- 页面“最后更新于”取自 Git 提交时间；克隆时若使用了浅克隆，所有页面会落到同一时间。
