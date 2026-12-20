# zola-vitepress-theme

把 [FreeBSD 中文社区](https://bsdcn.org) 使用的 VitePress 2 默认主题迁移到 [Zola](https://www.getzola.org/) 的主题。版式、字体、配色、数学公式、代码块与移动端交互按该站的 VitePress 配置逐项复刻，并提供从 GitBook（`SUMMARY.md`）项目导入内容的转换器。

- 固定导航栏、左侧栏、右侧页内目录、文档页脚与 404 页面
- 优先级溢出导航（`⋯` 菜单；三态外观切换与社交链接常驻顶栏）、导航下拉/手风琴、`activeMatch`、语言切换浮层与移动端抽屉
- 顶栏第二行图书分类导航、正文面包屑、图片题注、`outline_level = false`、侧栏初始折叠、站点页脚、明暗双 Logo、`show_site_title`
- 首页 hero/features 布局、Badge 组件、Intl 可配置的“最后更新于”格式
- 品牌色、`book.bsdcn.org` 同款右上角背景渐变、粉色/夜间墨绿导航胶囊与 H1–H4 标题配色
- MathJax 数学公式、行号、常驻文字复制按钮（`复制` / `已复制`）、medium-zoom 图片缩放
- Pagefind 中文搜索、`Ctrl K` 快捷键与模态结果面板
- 原生 Zola 多语言：`config.languages`、`page.translations` 与逐语言字体栈
- 读取 `SUMMARY.md` 生成侧栏；没有 `toc.json` 时从 Zola section 树自动生成
- 页面 → 最近 section → 站点的三级设置覆盖（MathJax、lightbox、复制按钮、目录层级）
- Open Graph/Twitter 卡片、真实译文 `hreflang` 与 404 `noindex`
- 可选 `image` 组件：同目录资源、宽高、懒加载与图注
- 本地 CSS/JS 默认 SRI（可关闭）、外链 `noopener noreferrer`
- 兼容 VitePress 的标题编号与锚点 ID

演示站点：<https://docs.bsdcn.org/zola-vitepress-theme/>。`.github/workflows/pages.yml` 只把《FreeBSD 从入门到跑路》转换成 Zola 单书站点，用于主题渲染与交互测试；多文档正式聚合由 [FreeBSD-Ask.github.io](https://github.com/FreeBSD-Ask/FreeBSD-Ask.github.io) 构建并部署到 Vercel。

## 快速开始：以 FreeBSD 中文手册为例

下面用 [FreeBSD-Ask/Handbook](https://github.com/FreeBSD-Ask/Handbook)（《FreeBSD 中文手册》，314 页）走一遍完整流程：克隆书稿、转换、本地预览。命令在 Linux、macOS 与 Git Bash 下均可直接执行。

### 1. 准备工具

| 工具 | 版本 | 用途 |
| ---- | ---- | ---- |
| [Zola](https://github.com/getzola/zola/releases) | 0.23.6 或更高 | 构建站点 |
| [Rust](https://www.rust-lang.org/tools/install) | 1.100.1（见 `tools/rust-toolchain.toml`） | 运行转换器与主题工具链 |
| [Pagefind](https://github.com/Pagefind/pagefind/releases) | 1.6.0 或更高（中文须用 extended 构建） | 生成搜索索引（需要搜索时） |

Zola 与 Pagefind 都提供独立二进制，解压后放进 `PATH` 即可；转换器是本仓库 `tools/` 里的 Rust 二进制，转换生成的站点不需要任何运行时。**中文站点必须使用 `pagefind_extended`**：标准版 `pagefind` 不切分没有空格的文本，整段汉字会被当成一个巨型词，搜索会召回大量无关页面。Windows 上请把 `zola.exe` 与 `pagefind_extended.exe` 所在目录加入 `PATH`；仓库里的 `scripts/install-pagefind.sh` 会按平台下载并校验扩展版。

### 2. 克隆书稿与主题

```sh
git clone https://github.com/FreeBSD-Ask/Handbook.git handbook
git clone https://github.com/FreeBSD-Ask/zola-vitepress-theme.git theme
```

### 3. 转换成 Zola 站点

```sh
cd theme
cargo run --release --manifest-path tools/Cargo.toml -p gitbook2zola -- build \
  --source ../handbook \
  --output ../handbook-site \
  --base-url http://127.0.0.1:1111 \
  --preset presets/handbook.json \
  --theme-path .
```

`presets/handbook.json` 是该书的站点预设：标题、顶部导航、社交链接与“编辑此页”地址。换一本书时复制一份 JSON，改掉这些值即可。转换器会：

- 解析 `SUMMARY.md`，生成 `toc.json` 与页面 `weight`；
- 把 `README.md` 映射为 `_index.md`，保留章节与页面顺序；
- 把相对 `.md` 链接改写为 `@/` 内部链接，把 `.gitbook/assets` 与 `public/` 复制到 `static/`；
- 按 VitePress 规则为 H2–H6 编号，并写入与 VitePress 一致的锚点 ID；
- 修复旧书稿里的 `#id-2.8.6.-…` 锚点、空链接、`SUMMARY.md` 链接与列表内围栏缩进，避免 `zola build` 的链接检查失败；
- 从 Git 提交时间生成“最后更新于”；
- 生成可直接运行的 `build.sh`（Zola → `feed.rss` 别名 → Pagefind）。

### 4. 本地预览

```sh
cd ../handbook-site
sh build.sh
python3 -m http.server 1111 --directory public
```

打开 <http://127.0.0.1:1111>，应看到《FreeBSD 中文手册》首页；左侧栏、页内目录、搜索与夜间模式都可用。`build.sh` 先执行 `zola build`，再把 `public/feed.xml` 复制为历史地址 `public/feed.rss`，最后运行 `pagefind_extended --site public` 生成索引。

需要只检查链接、不生成完整站点时：

```sh
cd handbook-site
zola check --skip-external-links
```

### 5. 生成物结构

```text
handbook-site/
├── content/                      # 转换后的 Markdown 页面（_index.md 为 section）
├── static/                       # 图片与附件
├── themes/zola-vitepress-theme/  # 指向主题仓库的符号链接（Windows 为 junction）
├── toc.json                      # 侧栏
├── zola.toml                     # 站点配置（由预设生成）
├── build.sh                      # zola build → feed.rss → pagefind
└── public/                       # 构建产物，部署时上传这个目录
```

## 部署

### GitHub Pages

把下面两个仓库换成自己的书稿与主题地址；`configure-pages` 会提供 `base_url`，转换时写进站点，子目录部署也不需要手改。

```yaml
name: Deploy

on:
  push:
    branches: [main]
  workflow_dispatch:

permissions:
  contents: read
  pages: write
  id-token: write

jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
        with:
          repository: FreeBSD-Ask/Handbook
          path: handbook
          fetch-depth: 0

      - uses: actions/checkout@v4
        with:
          repository: FreeBSD-Ask/zola-vitepress-theme
          path: theme

      - uses: taiki-e/install-action@v2
        with:
          tool: zola@0.23.6

      - uses: dtolnay/rust-toolchain@v1
        with:
          toolchain: 1.100.1

      - name: Install Pagefind
        run: bash scripts/install-pagefind.sh

      - name: Configure Pages
        id: pages
        uses: actions/configure-pages@v5

      - name: Convert
        working-directory: theme
        run: |
          cargo run --release --manifest-path tools/Cargo.toml -p gitbook2zola -- build \
            --source ../handbook \
            --output ../site \
            --base-url "${{ steps.pages.outputs.base_url }}" \
            --preset presets/handbook.json \
            --theme-path .

      - name: Build
        working-directory: site
        run: sh build.sh

      - uses: actions/upload-pages-artifact@v3
        with:
          path: site/public

  deploy:
    needs: build
    runs-on: ubuntu-latest
    environment:
      name: github-pages
      url: ${{ steps.deployment.outputs.page_url }}
    steps:
      - id: deployment
        uses: actions/deploy-pages@v4
```

### Vercel / Cloudflare Pages

构建设置：

| 项 | 值 |
| ---- | ---- |
| 构建命令 | `sh build.sh` |
| 输出目录 | `public` |
| 环境 | 预装 Zola 0.23.6 与 Pagefind 1.6.0，或先执行安装脚本 |

若平台镜像自带旧版 Zola，请用本仓库的 `scripts/install-zola.sh` 下载固定版本并校验 `zola --version`，不要依赖镜像预装的 `zola`。本仓库的 `scripts/` 提供可复用的部署脚本，`INSTALL_DIR` 环境变量可指定安装到哪个 `.local/bin`：

- `scripts/install-zola.sh`：Linux x86_64 的 Zola 0.23.6 musl 二进制，校验 SHA-256 后安装为 `zola`。
- `scripts/install-pagefind.sh`：按平台安装 Pagefind 1.6.0 扩展版并校验 SHA-256，同时提供 `pagefind` 兼容链接。
- `scripts/build-site.sh`：`zola build` → 复制 `feed.rss` 别名 → 优先用 `pagefind_extended` 建索引；带站点目录参数时可从仓库其他目录调用。`gitbook2zola` 与 `dbtool` 生成的 `build.sh` 都是它的逐字副本。

[FreeBSD-Ask.github.io](https://github.com/FreeBSD-Ask/FreeBSD-Ask.github.io) 的 `vercel.json` 即通过这三个脚本构建 `demo/`，不再维护站点自写脚本。

部署到子路径（例如 `https://example.com/docs/`）时，把 `--base-url` 设成完整前缀即可，页面内所有资源与 `@/` 链接都会跟着走。

## 主题结构

| 路径 | 说明 |
| ---- | ---- |
| `theme.toml` | 主题元数据与默认配置 |
| `templates/` | Tera 模板与组件（`components/` 为可复用组件：导航、侧栏、SEO、图片、设置等） |
| `sass/` | 主题样式；`sass/vendor/` 是上游默认主题样式表的副本（注释已中性化） |
| `static/fonts/` | Inter、Inter Core、霞鹜文楷屏幕阅读版与等宽版字体子集 |
| `static/js/` | 主题交互、Pagefind 搜索、medium-zoom 与 MathJax |
| `scripts/` | 统一的构建与工具安装脚本：`build-site.sh`、`install-zola.sh`、`install-pagefind.sh`、`install-rumdl.sh` |
| `tools/crates/gitbook2zola` | GitBook → Zola 内容转换器（单书；`--config` 为多书聚合） |
| `tools/crates/gitbook2zola-core` | 转换核心：SUMMARY 解析、多书合并、链接与资源改写、旧书稿修复 |
| `tools/crates/xtask` | 资源生成与校验：vendor CSS、字体、图标、文案键集、`guard`、`coverage-gate`、演示站构建 |
| `tools/crates/zola-toc` | TOC v1 类型与校验 |
| `tools/crates/zola-sep-qa` | 主题 fixture 验收 |
| `tools/crates/zola-sep-audit` | 构建产物审计 |
| `tools/crates/zola-sep-e2e` | 浏览器验收门（自建 CDP，替代 Playwright） |
| `presets/freebsd.json` | 《FreeBSD 从入门到跑路》站点预设 |
| `presets/handbook.json` | 《FreeBSD 中文手册》站点预设（快速开始所用） |
| `content/`、`zola.toml` | 可直接运行的演示站点 |

## 字体

`zh-CN` 页面的正文字体栈以 **霞鹜文楷屏幕阅读版**（`LXGW WenKai GB Screen`）打头，其后是 `Inter Core` 与系统 CJK 字体；粗体沿用正文字体栈，不另切字体。代码块与行内代码使用同一字体的等宽版 **霞鹜文楷屏幕阅读版等宽**（`LXGW WenKai Mono GB Screen`），即用 Inconsolata 打底、内嵌拉丁字符的构建。`ja`、`ko` 页面采用 VitePress 2 的默认语言字体栈。Noto Sans SC 不再随主题分发。

字体文件与 `static/css/fonts.css` 可用 `cargo run -p xtask -- build-fonts` 重新生成；版本与来源见文件头注释。

## 搜索

搜索界面由 Pagefind 提供，样式与交互移植自 `vitepress-plugin-pagefind` 0.4.22（线上站所用版本）。搜索默认关闭；在站点 `zola.toml` 中设 `pagefind = true`，并在 `zola build` 之后生成索引：

```sh
zola build
pagefind_extended --site public
```

`pagefind_extended` 用官方独立二进制：从 [Pagefind 发布页](https://github.com/Pagefind/pagefind/releases) 下载文件名带 `pagefind_extended-` 前缀的压缩包，解压后放进 `PATH`。主题使用者不需要 Node.js、Bun 或 Python。不要用标准版 `pagefind`：它不切分没有空格的中文、日文与泰文，整段汉字会被当成一个词，中文搜索会变成一堆整页命中；扩展版内置 jieba 分词，查询与索引才按词对齐。

Pagefind 按 `<html lang>` 分别建索引，浏览器端只搜索当前语言；查询分词也使用页面自身语言，中文、日文、泰文按词切分，英文等以空格分词的语言保持原样。

中文、日文、韩文、泰文查询会额外取前 25 个候选，再按“原始查询的精确短语、标题/小节命中、页面长度”重排，并优先展示命中短语的小节。Pagefind 本身按词做 AND 匹配，像“文件系统”这样的词会同时命中只含“文件”或只含“系统”的长页面；重排把真正连续出现该短语的章节顶到前面。英文等以空格分词的语言仍按 Pagefind 原顺序返回，不做额外请求。代价是这类查询首次最多取 25 个 fragment，冷缓存下会比英文查询慢。

窄屏（≤560px）下搜索结果面板铺满视口，遮罩不可见：点击输入框、按钮与结果项以外的空白处都会关闭面板，拖动结果列表不会误触；桌面端仍是点击对话框外的遮罩关闭。

站点若由 `gitbook2zola` 或 `dbtool` 生成，会自带一份 `build.sh`（`scripts/build-site.sh` 的逐字副本），运行 `sh build.sh` 即可完成这两步，并把 `public/feed.xml` 复制为 `/feed.rss`（Zola 的模板加载器只接受 `html/xml/md/txt/json/ics` 扩展名，`feed.rss` 只能由构建步骤发布到历史地址）。

## 多语言

主题使用 Zola 原生的多语言机制：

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
```

- 语言代码即 `<html lang>`，也是页面翻译文件的后缀（`page.en.md`）；
- `extra.language_names` 提供切换器里的显示名（对应 VitePress `locales.*.label`）；其他语言缺失时回退到该语言的 `[languages.<code>.translations] language_name`，再退到语言代码。当前语言自己的 `[translations]` 表不在模板上下文里，因此当前语言的显示名仍需写进 `extra.language_names`；
- `extra.i18n.<lang>` 覆盖界面文案（VitePress `locales.*.themeConfig`）。Zola 不会把当前语言的 `[translations]` 表暴露给模板，因此逐语言文案走 `extra`；
- 只要配置了 `[languages]`，切换器就会渲染三种形态：导航栏浮层、移动端折叠面板、`⋯` 菜单分组。目标页面存在译文时直接链接译文，否则回到该语言首页，连首页也不存在时省略该语言，避免死链和构建失败；
- 导航里的 `@/` 链接按当前语言解析，缺少译文时回退到默认语言；任何语言都不存在的目标会被隐藏，不会让构建失败；
- 转换器为每种语言生成 `toc.<lang>.json` 侧栏（缺失时回退 `toc.json`），某语言没有的条目不会出现在该语言的侧栏里。

## 数学公式

页面正文检测到公式分隔符时主题才加载 MathJax 4（`static/js/mathjax/tex-svg.js`）及其 New Computer Modern 字体；代码块与行内代码会先剔除，所以含 shell 提示符 `$` 的页面不会误加载。页面可用 `[extra] math = false` 关闭，或 `true` 强制启用。块级公式使用 `$$...$$`；转换器会把跨行公式包进原始 HTML 块，避免 CommonMark 把 LaTeX 中的 `\\` 当作转义。

MathJax 4 按需加载生僻字形，主题把字体范围与 TeX 扩展一并放在 `static/js/mathjax/`，并显式指定 `loader.paths.fonts`，因此渲染时不访问任何 CDN；语音与 Braille worker 和 VitePress 站一样不启用。

## 从 GitBook 迁移

```sh
cargo run --release --manifest-path tools/Cargo.toml -p gitbook2zola -- build \
  --source ../FreeBSD-Ask \
  --output ../site \
  --base-url https://docs.bsdcn.org \
  --preset presets/freebsd.json \
  --theme-path ../zola-vitepress-theme
```

转换器的处理步骤见“快速开始”第 3 节。详细说明与已知差异见演示站的 `content/guide/gitbook.md`。

### 契约与迁移路线

2026-12-08 冻结了 GitBook 导入的 v1 契约，目标是 stock Zola 加构建期 Rust 导入器，不 fork Zola：

- [TOC v1 Schema](schema/toc.schema.json)
- [站点配置 Schema](schema/site.schema.json)
- [GitBook 导入契约](docs/contracts/gitbook.md)
- [无 Node 工具链契约](docs/contracts/no-node.md)
- [运行时性能分析（2026-12-10）](docs/performance/runtime-2026-12-10.md)

v1 与 1.x 导入器的**主要差异**（`key` 带 `.md`、`referenced` 资产默认、HTML 清洗、退出码分层、根 section 的 `nav_key`、多书 `nav_key` 前缀、多语言资源深度等）在 `docs/contracts/gitbook.md` 各节的“差异”段落中逐项标注。Rust 导入器迁移落地时产物与 1.x 实现逐字节一致（冻结基线清单见 `tests/parity/manifest.sha256`）；后续选项化与去硬编码改动（居中性默认文案、`[extra]` 透传、根 TOC 不强制书名号等）以 `CHANGELOG.md` 为准，不再逐字节追该冻结基线。

## 多文档站点

一个 Zola 站点可以同时承载多本书。每本书放在自己的顶层目录下，页面 URL 带 `/<slug>/` 前缀：

| 路径 | 内容 |
| ---- | ---- |
| `content/<slug>/` | 一本书转换后的页面与 `_index.md` |
| `static/<slug>/` | 该书的图片与附件；页面里的相对路径随 URL 前缀自然生效 |
| `toc.doc.<slug>.json` | 该书独立的侧栏；主题按当前页面的顶层目录选择 |

根 `content/_index.md` 和 `toc.json` 作为文档入口；导航里的 `@/<slug>/_index.md` 指向各书首页。主题优先读取 `toc.doc.<slug>.json`，没有时回退 `toc.<lang>.json` 或 `toc.json`，所以单文档站点不受影响。所有文档默认收进顶栏的“文档”点击菜单，避免十几本书把导航栏挤成一排；给文档标上分类后，书目改由顶栏下方的第二行分类导航承载（见下文）。

仓库里的 Rust 转换器就是现成实现：`gitbook2zola build --config docs.json` 读取文档清单，`--site-config` 提供站点级配置：

```sh
cargo run --release --manifest-path tools/Cargo.toml -p gitbook2zola -- build \
  --sources sources \
  --output demo \
  --base-url https://example.com/docs \
  --theme-path . \
  --config docs.json \
  --site-config site.toml
```

`docs.json` 是文档数组，每项写 `slug`、`dir`（`--sources` 下的目录名）、`title`、`repo`，可选 `branch`（编辑链接指向的分支，缺省为 `main`）、`assets`（`all` 或 `referenced`）、`group` 与 `subtitle`（副标题）。

`site.toml` 是**项目配置文件**，只保存部署方自己的值，与主题仓库里的**主题配置文件** `theme.toml` 分离。顶层写站点身份与构建输入：`title`、`description`、`default_language`、`analytics_google` 与 `analytics_google_loader`、`nav_docs_title`、`nav_extra`、`social_links`、`[footer]`，以及可选的首页 Markdown。主题选项的覆盖写在 `[extra]` 表中，构建器将其中的键**通用透传**到生成的 `zola.toml`（包括 `site_title`、`logo`、`logo_width`、`logo_height`、`favicon`、`favicon_version`、`og_image`、`og_locale`、`custom_css`、`feed_url`、`sidebar_offset`、`nav_title_fit`、`outline_level`、`pagefind`、`pagefind_branding`、`math`、`lightbox`、`copy_code`、`integrity`、`not_found`、`last_updated_date_style`、`last_updated_time_style`、`last_updated_locale`，以及主题以后新增的选项、`i18n`、`language_names`、`font_preload` 等嵌套表）；未写出的键由 Zola 递归合并主题 `theme.toml` 的默认值。Zola 顶层设置（`minify_html`、`feed_limit`、`feed_filenames`、`generate_sitemap`、`generate_robots_txt`、`skip_content_templating`、`slugify`、`markdown.highlighting`、`link_checker` 等）可在可选的 `[zola]` 表中覆盖，键按白名单校验，`base_url`/`title`/`description`/`default_language`/`theme`/`extra` 由构建器负责、不允许覆盖。旧版把主题选项直接写在顶层的平铺布局仍然兼容，同一键同时出现时 `[extra]` 优先。主题仓库不内置任何站点值；不传 `--site-config` 时只生成英文中性默认值（`title = "Multi-document site"`、`default_language = "en"`、`nav_docs_title = "Documents"`）。`--site-assets <目录>` 会把目录内全部普通文件按相对路径安全复制到生成站点的 `static/` 根（拒绝符号链接与越界路径），不会按固定文件名猜测或自动改写 `logo`/`favicon`，图标路径由 `site.toml [extra]` 显式指定。脚本会分别转换、合并 `content/` 与 `static/`、重写 `@/` 链接、生成每本书的 `toc.doc.<slug>.json`，并把旧书稿里的 GitBook 锚点映射到转换器生成的标题 ID；随后 `sh build.sh` 执行 Zola 构建与 Pagefind 全站索引。

文档较多时，给 `docs.json` 里的文档加上 `group`（至多 40 个字符），顶栏下方就会出现第二行分类导航，例如聚合站点的“FreeBSD 从入门到跑路 / 期刊 / 官方文档 / 文章与书籍”。分类按 `group` 在清单中首次出现的顺序排列，没有写 `group` 的文档归入以 `nav_docs_title` 命名的分类，书目不会丢失；只含一个文档的分类直接链接到该文档，其余分类点击后展开书目。只要有文档写了 `group`，顶栏第一行就不再输出“文档”菜单，`nav` 只保留 `nav_extra` 的平铺项；全部文档都没有 `group` 时维持原样。这份数据写在生成站点 `zola.toml` 的 `[extra] section_nav` 里。

`site.toml` 的 `[footer]` 表会写入生成站点的 `[extra] footer`，由主题渲染为站点页脚。`message` 与 `copyright` 都是可选的：

```toml
[footer]
message = "用 Zola 构建"
copyright = "© 2026 Example"
```

正式的多文档聚合站使用 `FreeBSD-Ask.github.io` 仓库：`docs.json` 列出全部中文文档，CI 负责同步子模块与构建，Vercel 负责发布。主题仓库的 Pages 只保留单书测试，避免把全部文档的部署体积压到 GitHub Pages 上。

## 与 VitePress 的差异

- Zola 的页面 URL 默认带尾部斜杠，VitePress 的 `cleanUrls` 不带。
- VitePress 的 `::: tip` 容器语法不在 Zola 的 Markdown 解析范围内，请使用 GitHub 提示块（`> [!TIP]`）或普通引用块。
- 代码块的包装元素由 CSS 直接作用在 `pre.giallo` 上（Zola 不提供包装钩子），复制按钮由脚本追加；行号由 CSS 计数器生成并在横向滚动时固定，复制按钮与语言标签通过 `--giallo-scroll-x` 反向平移，始终贴住代码块右边框。
- 导航栏搜索框左缘与 H1 左缘（正文列左缘）重合，不随段落 2em 首行缩进右移。
- “在 GitHub 上编辑此页”在窄屏与桌面端都保持 VitePress 的 14px 行内文字链接（图标 + 文字，不做整行描边按钮）；窄屏下编辑链接与更新时间之间留 12px 段间距，更新时间段落不继承正文的 2em 首行缩进。
- 桌面端空间不足时，只把菜单项与语言切换收进 `⋯` 菜单；外观切换与社交链接（含 RSS 入口）常驻顶栏，不会随其他内容折叠。
- 主题按 FreeBSD 中文社区的配置只渲染一个 RSS 入口，不复刻该站由插件叠加出的重复图标。
- `feed_url` 只用于默认语言的自动发现地址（例如主机层的 `/feed.rss` 别名）；其他语言自动发现指向 Zola 为各自生成的 `/<lang>/feed.xml`。
- `main.css`、`fonts.css`、`theme.js`、`search.js` 与 medium-zoom 通过 `get_url(cachebust=true)` 附加内容哈希，部署后无需手动清浏览器缓存；同时输出 sha384 SRI（`extra.integrity`，默认开启）。若 CDN/反向代理会改写资源，或站点会以与 `base_url` 不同的域名访问，请把 `integrity` 设为 `false`，否则浏览器会按 CORS 规则拒绝加载。
- 不包含评论插件：FreeBSD 中文社区站点的 Giscus 评论按部署要求撤下，主题不加载任何第三方评论。
- 演示站 `zola.toml` 的 `[extra]` 列出了全部主题选项；多书构建器生成的配置只写出项目配置提供的键，其余由 Zola 合并主题 `theme.toml` 默认值，单书转换器仍写出完整配置。

## 开发

演示站点就是主题仓库本身。以下命令用本仓库的 Rust 工具链；它只是开发依赖，主题使用者与转换器生成的站点都不需要它：

```sh
cargo build --release --manifest-path tools/Cargo.toml
cargo run --release --manifest-path tools/Cargo.toml -p xtask -- build   # zola build + feed.rss 别名 + pagefind
cargo run --release --manifest-path tools/Cargo.toml -p zola-sep-audit -- public --config=zola.toml   # 检查产物：主题资源无外联，资源可解析，alt/SRI/锚点完整
zola serve
```

上游样式与字体的同步任务需要网络：`cargo run -p xtask -- sync-vendor-css`、`build-fonts`、`build-icons`，均支持 `--check` 以校验仓库中的产物是否过期。

## 许可与致谢

主题以 BSD-2-Clause 许可发布。VitePress、Inter、霞鹜文楷、MathJax、medium-zoom、Pagefind、Simple Icons 与 Lucide 的许可见 [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md)。
