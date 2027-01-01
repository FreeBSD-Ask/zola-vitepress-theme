# zola-vitepress-theme

把 [FreeBSD 中文社区](https://bsdcn.org) 使用的 VitePress 2 默认主题移植到 [Zola](https://www.getzola.org/) 的文档主题，并附带 GitBook（`SUMMARY.md`）→ Zola 转换器。

- 演示与文档站：<https://docs.bsdcn.org/zola-vitepress-theme/>（纯粹的主题能力演示 + 主题部署文档，由本仓库自身的 `content/` 构建）
- 站内文档：[快速开始](content/guide/getting-started.md)、[站点配置](content/guide/configuration.md)、[部署](content/guide/deployment.md)、[能力演示](content/showcase/_index.md)
- 许可：BSD-2-Clause（第三方资源见 [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md)）

## 三步部署一个 GitBook 项目

前提：书稿仓库里有一份 `SUMMARY.md`，GitHub Pages 的发布源设为 **GitHub Actions**。

### 1. 加一个十几行的工作流

新建 `.github/workflows/deploy.yml`：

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
  deploy:
    uses: FreeBSD-Ask/zola-vitepress-theme/.github/workflows/deploy-pages.yml@51e50fd3a4eeb3229c6ea69874b4b32b78e1b00c # v1.3.0
```

### 2. 推送

```sh
git add .github/workflows/deploy.yml && git commit -m "Deploy docs" && git push
```

### 3. 打开 Settings → Pages 给出的站点地址

完成。工作流会按需安装固定版本的 Zola、Pagefind 与转换器二进制并完成转换、内链检查、构建与发布；消费方不需要 Rust、Node、Python，也不需要写构建脚本。

需要自定义时，只传想改的输入（其余保持默认）：

```yaml
jobs:
  deploy:
    uses: FreeBSD-Ask/zola-vitepress-theme/.github/workflows/deploy-pages.yml@51e50fd3a4eeb3229c6ea69874b4b32b78e1b00c # v1.3.0
    with:
      preset: deploy/preset.json   # 站点标题、导航、社交链接、编辑链接
      site-assets: static          # 站点图标等，整目录复制到 static/
      language: zh-CN              # 默认 auto：按标题判断；预设写了 default_language 时以预设为准
```

`preset.json` 是普通 JSON，只写站点自己的值：

```json
{ "title": "FreeBSD 中文手册", "site_title": "FreeBSD 中文社区",
  "edit_link_pattern": "https://github.com/FreeBSD-Ask/Handbook/edit/main/:path" }
```

`uses:` 后的 40 位提交 SHA 是 `v1.3.0` 的发布提交，行尾注释记录对应版本。不要写可移动的 `v1` 标签：标签在服务端可以被移动，外部工作流会在未经本仓库评审的情况下改变，还会触发 GitHub 代码扫描的 `actions/unpinned-tag` 告警；升级时按[部署文档](content/guide/deployment.md#versions)解析目标版本的提交 SHA 并替换。

工作流会用调用时固定的工作流提交检出主题；需要临时指定其他主题版本时传 `theme-ref`（分支、标签或提交 SHA）。`source` 与 `summary` 用于 `SUMMARY.md` 不在仓库根目录的书稿。

## 不用 GitHub Pages

同一套逻辑也以复合 Action 提供，Vercel、Netlify 或本地脚本都能复用：

```yaml
- uses: actions/checkout@v7
- uses: actions/checkout@v7
  with: { repository: FreeBSD-Ask/zola-vitepress-theme, path: .theme }
- id: build
  uses: ./.theme/.github/actions/build
  with:
    base-url: https://example.com
    preset: deploy/preset.json
# ${{ steps.build.outputs.site }} 就是要发布的目录（已含 Pagefind 索引）
```

本地等价命令（只需 sh/bash 与 curl，不需要 Rust、Node 或 Python）：

```sh
INSTALL_DIR="$PWD/.local/bin" bash scripts/install-zola.sh
INSTALL_DIR="$PWD/.local/bin" bash scripts/install-pagefind.sh
INSTALL_DIR="$PWD/.local/bin" bash scripts/install-gitbook2zola.sh
export PATH="$PWD/.local/bin:$PATH"
gitbook2zola build --source ../book --output ../site --theme-path . --base-url http://127.0.0.1:1111
sh ../site/build.sh
```

`install-gitbook2zola.sh` 从 GitHub Release 下载与 `.gitbook2zola-version` 一致的预编译二进制并校验 SHA-256；从源码编译时才需要 Rust。

## 多书聚合站

`docs.json` + `sources/` + `site.toml` 的多书仓库用另一个可复用工作流，它同时负责子模块指针同步、构建与 Vercel 部署分支：

```yaml
jobs:
  deploy:
    uses: FreeBSD-Ask/zola-vitepress-theme/.github/workflows/deploy-multidoc.yml@51e50fd3a4eeb3229c6ea69874b4b32b78e1b00c # v1.3.0
    with:
      base-url: https://doc.bsdcn.org   # deploy: false 只构建不推送
```

聚合仓库的每个内容子模块与主题子模块都要在 `.gitmodules` 里写 `branch = main`（新增用 `git submodule add -b main …`，已有用 `git submodule set-branch -b main <path>`）：同步作业只读这个字段，缺失时回退 `origin/HEAD` 并告警。固定的提交 SHA 约束可复用工作流文件本身，主题代码仍由 `themes/zola-vitepress-theme` 子模块按 `branch = main` 同步。输入与输出见[部署文档](content/guide/deployment.md#multidoc)与[工作流参考](content/reference/workflows.md)。

## 作为主题安装

主题本身是标准 Zola 主题，任何 Zola 站点都可以直接使用：

```sh
git submodule add -b main https://github.com/FreeBSD-Ask/zola-vitepress-theme themes/zola-vitepress-theme
```

`-b main` 会写入 `.gitmodules` 的 `branch = main`；已有子模块用 `git submodule set-branch -b main themes/zola-vitepress-theme` 补上。这一步不能省：没有 `branch` 时 `git submodule update --remote` 只能猜远端默认分支，多书聚合工作流的同步步骤也会回退到 `origin/HEAD`，详见[部署文档的子模块说明](content/guide/deployment.md#submodule-main)。

```toml
# zola.toml
base_url = "https://example.com"
title = "我的文档"
author = "站点作者"
theme = "zola-vitepress-theme"
compile_sass = false          # 主题的 Sass 由 Zola 无条件编译
default_language = "zh-CN"
feed_filenames = ["rss.xml", "atom.xml"]

# 代码块配色跟随明暗开关
[markdown.highlighting]
style = "inline"
light_theme = "github-light-high-contrast"
dark_theme = "github-dark-high-contrast"
error_on_missing_language = true
add_color_scheme = false
data_attr_position = "pre"
```

所有可调项在 `theme.toml` 的 `[extra]` 里都有默认值；站点只需覆盖想改的键（Zola 递归合并主题默认值），也可把任意选项写进 `[extra.zvt]` 命名空间（`extra.zvt.<key>` 优先于同层 `extra.<key>`，保留 `false`/空字符串覆盖）。订阅默认原生产出 `rss.xml` 与 `atom.xml`，构建脚本同时生成旧 `/feed.rss`、`/feed.xml` 兼容副本；顶层 `author` 为 RSS、Atom、JSON Feed 与 Article JSON-LD 提供默认作者；正文第一段后写 `<!-- more -->` 可让订阅只输出摘要（转换器自动为带日期的页面插入）。完整选项、组件、多语言、无障碍与部署说明见站内文档的[站点配置](content/guide/configuration.md)、[部署](content/guide/deployment.md)、[组件](content/reference/components.md)与[从 GitBook 迁移](content/guide/gitbook.md)。

**安全响应头**：主题自带四份 `static/_headers` 变体（Cloudflare Pages / Netlify 识别；GitHub Pages 不读取 `_headers`，反而原样发布，部署前务必 `rm -f public/_headers*` 并在 Cloudflare Transform Rules 或前置代理注入同名指令，见 `content/guide/deployment.md#cloudflare-preview`）：严格默认、`_headers.pagefind`（含 WebAssembly 与 Web Worker 权限）、`_headers.analytics`（放行 Google Analytics 的脚本与上报域）与 `_headers.pagefind.analytics`（两者合并）。`script-src` 一律不含 `'unsafe-inline'`（外观初始化、MathJax 配置与 GA 初始化均已外置为带 SRI 的静态脚本，只保留 `application/ld+json` 数据块），`img-src` 允许 `https:` 外部图片。构建脚本按构建产物 HTML 实际引用的 `js/search.js` 与 GA 脚本自动选择变体。站点若提供自己的 `static/_headers`，请删去首行 `# zola-vitepress-theme default headers` 标记，避免构建脚本覆盖。Vercel 部署用 `cargo xtask gen-vercel-json` 生成薄 `vercel.json`（CSP 从 `_headers.pagefind.analytics` 派生，`vercel-install.sh`/`vercel-build.sh` 从生成站点 `zola.toml` 解析主题目录，预览部署自动用 `VERCEL_BRANCH_URL`/`VERCEL_URL` 覆写 `base_url`），聚合站由 `deploy-multidoc.yml` 发布阶段重生成防漂移；字段语义、缓存策略与官方文档核对见[部署文档的 Vercel 一节](content/guide/deployment.md#vercel)。

**版本要求**：`theme.toml` 的 `min_version`（当前 `0.23.6`）是主题的最低支持版本，但 Zola 只把 `theme.toml` 的 `[extra]` 递归合并进站点配置，其余字段（包括 `min_version`）仅作元数据，Zola 不做运行时强制——旧版 Zola 不会给出“版本太低”的提示，只会报模板解析错误。请用 `zola --version` 确认版本后再构建；本主题的构建脚本与 CI 固定 Zola 0.23.6。

## 与 VitePress 的差异

主题的目标是**外观与阅读体验**对齐，而不是复刻运行时。以下差异是有意保留的，不是缺陷：

| 类别 | 差异 | 处理建议 |
| ---- | ---- | -------- |
| URL 形式 | Zola 页面 URL 带尾斜杠；参考站 `cleanUrls` 不带 | 由托管平台或反向代理补 `try_files`，或用服务器端重定向 |
| 客户端能力 | 没有 SPA 路由、按需编译、Vue 组件与水合 | 用静态 HTML/CSS/原生 JS 等价实现；`docs/contracts/` 与 `docs/` 说明逐项取舍 |
| 内容容器语法 | `::: tip` 等专属容器不解析 | 改写为 GitHub 提示块（`> [!TIP]`）或主题组件 |
| 页面动作组 | 不做右上角编辑/更多/复制 Markdown/导出 PDF/MCP 等按钮 | 保留页脚的“在 GitHub 上编辑此页面” |
| 搜索 | 用 Pagefind 扩展版而不是内建索引 | 中文、日文、泰文必须用 `pagefind_extended`；`static/js/search.js` 为 CJK 重排 |
| 图表与统计 | 不内置评论与站点统计 | 需要时由站点自行配置（`analytics_google` 是唯一内置入口） |
| 无障碍配色 | 左右目录选中项保留参考站的浅粉底，文字压深到满足 WCAG AA（左 4.99:1、右 4.85:1） | 无需处理；见[外观与无障碍](content/showcase/accessibility.md) |
| 主题切换存储 | 键为 `zola-theme-appearance` | 站点无需关心；不要读旧键 |
| 分类与分页 | 主题不提供 Zola 的 taxonomy 模板与分页控件：声明 `taxonomies` 会因缺少 `taxonomy_single.html` 而构建失败，`paginate_by` 只会生成无翻页入口的重复页面 | 用侧栏、`toc.json` 与面包屑组织内容；不要启用 `taxonomies` 或 `paginate_by`（详见[站点配置](content/guide/configuration.md)） |

更细的导入与行为差异见 [docs/contracts/gitbook.md](docs/contracts/gitbook.md) 的“实现状态”与“明确不做”，模板与配置约定见 [AGENTS.md](AGENTS.md)。

## 仓库结构

| 路径 | 说明 |
| ---- | ---- |
| `templates/`、`sass/`、`static/` | 主题本体：Tera 2 模板、样式、字体与运行时脚本 |
| `theme.toml` | 主题元数据与全部 `[extra]` 默认值 |
| `tools/crates/gitbook2zola` | GitBook → Zola 转换器（单书与 `--config` 多书） |
| `tools/crates/gitbook2zola-core` | 转换核心：SUMMARY 解析、链接/资源改写、多书合并 |
| `tools/crates/xtask` | 资源生成、`guard`、`coverage-gate`、演示站构建 |
| `tools/crates/zola-sep-{qa,audit,e2e}` | fixture 验收、产物审计、浏览器验收门 |
| `scripts/` | 统一构建与安装脚本（`build-site.sh` 是生成站 `build.sh` 的唯一来源，`ci-build.sh` 是两个复合 Action 的共同实现） |
| `.github/workflows/deploy-pages.yml` | 单书 Pages 可复用工作流（引用时固定到发布提交 SHA） |
| `.github/workflows/deploy-multidoc.yml` | 多书聚合可复用工作流（引用时固定到发布提交 SHA） |
| `.github/workflows/release.yml` | 多平台 `gitbook2zola` 发布与 `v1` 标签维护（标签用于解析发布提交，不作为调用引用） |
| `.github/actions/build/`、`.github/actions/build-multidoc/` | 单书与多书复合 Action |
| `content/`、`zola.toml`、`toc.json` | 主题能力演示与部署文档站（Pages 直接构建仓库自身） |
| `docs/performance/` | 运行时性能报告与 SVG 火焰图 |

## 开发

```sh
cargo build --release --manifest-path tools/Cargo.toml
PATH="$PWD/../tools:$PATH" cargo run --release --manifest-path tools/Cargo.toml -p xtask -- build
cargo test --workspace --manifest-path tools/Cargo.toml --locked
cargo run --release --manifest-path tools/Cargo.toml -p zola-sep-qa
cargo run --release --manifest-path tools/Cargo.toml -p zola-sep-audit -- public --config=zola.toml
cargo run --release --manifest-path tools/Cargo.toml -p xtask -- cache check
```

`cache check` 对照 `tools/cache-budget.toml` 检查 `tools/target`（或 `CARGO_TARGET_DIR`）的占用；`cache clean` 默认 dry-run，`--apply` 才删除，`--scope work` 可清理 `.cache/theme-tests`、`.cache/e2e-site`、`public`、`.local`、`node_modules` 与 `.mimosa` 等可重建产物。缓存与构建产物的目标、适用范围与验收标准见 [AGENTS.md](AGENTS.md) 的“缓存与构建产物治理”一节。

仓库约定（Tera 2、安全边界、提交策略）见 [AGENTS.md](AGENTS.md)；上游一致性检查与升级流程见 [docs/upgrade-playbook.md](docs/upgrade-playbook.md)。
