# zola-vitepress-theme

把 [FreeBSD 中文社区](https://bsdcn.org) 使用的 VitePress 2 默认主题移植到 [Zola](https://www.getzola.org/) 的文档主题，并附带 GitBook（`SUMMARY.md`）→ Zola 转换器。

- 演示站：<https://docs.bsdcn.org/zola-vitepress-theme/>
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
    uses: FreeBSD-Ask/zola-vitepress-theme/.github/workflows/deploy-pages.yml@v1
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
    uses: FreeBSD-Ask/zola-vitepress-theme/.github/workflows/deploy-pages.yml@v1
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

工作流会用调用时固定的工作流版本（`@v1` 对应的提交）检出主题；需要临时指定其他主题版本时传 `theme-ref`（分支、标签或提交 SHA）。`source` 与 `summary` 用于 `SUMMARY.md` 不在仓库根目录的书稿。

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
    uses: FreeBSD-Ask/zola-vitepress-theme/.github/workflows/deploy-multidoc.yml@v1
    with:
      base-url: https://doc.bsdcn.org   # deploy: false 只构建不推送
```

## 作为主题安装

主题本身是标准 Zola 主题，任何 Zola 站点都可以直接使用：

```sh
git submodule add https://github.com/FreeBSD-Ask/zola-vitepress-theme themes/zola-vitepress-theme
```

```toml
# zola.toml
base_url = "https://example.com"
title = "我的文档"
theme = "zola-vitepress-theme"
compile_sass = false          # 主题的 Sass 由 Zola 无条件编译
default_language = "zh-CN"

# 代码块配色跟随明暗开关
[markdown.highlighting]
style = "inline"
light_theme = "github-light"
dark_theme = "github-dark"
add_color_scheme = false
data_attr_position = "pre"
```

所有可调项在 `theme.toml` 的 `[extra]` 里都有默认值；站点只需覆盖想改的键（Zola 递归合并主题默认值）。完整选项、组件、多语言与无障碍说明见演示站的[站点配置](content/guide/configuration.md)与[从 GitBook 迁移](content/guide/gitbook.md)。

## 仓库结构

| 路径 | 说明 |
| ---- | ---- |
| `templates/`、`sass/`、`static/` | 主题本体：Tera 2 模板、样式、字体与运行时脚本 |
| `theme.toml` | 主题元数据与全部 `[extra]` 默认值 |
| `tools/crates/gitbook2zola` | GitBook → Zola 转换器（单书与 `--config` 多书） |
| `tools/crates/gitbook2zola-core` | 转换核心：SUMMARY 解析、链接/资源改写、多书合并 |
| `tools/crates/xtask` | 资源生成、`guard`、`coverage-gate`、演示站构建 |
| `tools/crates/zola-sep-{qa,audit,e2e}` | fixture 验收、产物审计、浏览器验收门 |
| `scripts/` | 统一构建与安装脚本（`build-site.sh` 是生成站 `build.sh` 的唯一来源） |
| `.github/workflows/deploy-pages.yml` | 单书 Pages 可复用工作流 |
| `.github/workflows/deploy-multidoc.yml` | 多书聚合可复用工作流 |
| `.github/actions/build/` | 单书复合 Action（转换 + 构建 + Pagefind） |
| `content/`、`zola.toml` | 可直接运行的演示站点 |

## 开发

```sh
cargo build --release --manifest-path tools/Cargo.toml
PATH="/d/zola-vitepress-theme/tools:$PATH" cargo run --release --manifest-path tools/Cargo.toml -p xtask -- build
cargo test --workspace --manifest-path tools/Cargo.toml --locked
cargo run --release --manifest-path tools/Cargo.toml -p zola-sep-qa
cargo run --release --manifest-path tools/Cargo.toml -p zola-sep-audit -- public --config=zola.toml
```

仓库约定（Tera 2、安全边界、提交策略）见 [AGENTS.md](AGENTS.md)；上游一致性检查与升级流程见 [docs/upgrade-playbook.md](docs/upgrade-playbook.md)。
