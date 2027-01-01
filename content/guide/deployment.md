+++
title = "部署"
description = "把主题站或 GitBook 书稿部署到 GitHub Pages、Vercel 与 Netlify：固定到提交 SHA 的可复用工作流 deploy-pages.yml、复合 Action、多书聚合工作流与发布流水线。"
date = 2026-12-22
weight = 3
[extra]
nav_key = "guide/deployment"
edit_path = "guide/deployment.md"
+++

# 部署

主题提供三层部署入口，按仓库形态选用：

<!-- more -->

| 场景 | 入口 | 目标平台 |
| ---- | ---- | ---- |
| 普通 Zola 站点（自己维护 `content/` 与 `zola.toml`） | 自行构建并上传 `public/`；可参考本仓库的 [Pages 工作流](#theme-pages) | 任意静态托管 |
| GitBook 单书仓库（根目录有 `SUMMARY.md`） | 可复用工作流 `deploy-pages.yml`（固定到提交 SHA），或复合 Action `build` | GitHub Pages；Vercel、Netlify、脚本 |
| 多书聚合仓库（`docs.json` + `sources/` + `site.toml`） | 可复用工作流 `deploy-multidoc.yml`（固定到提交 SHA），或复合 Action `build-multidoc` | Vercel（推送部署分支）或仅构建 |

三种入口共用 `scripts/ci-build.sh` 的同一套逻辑：安装固定版本的 Zola、Pagefind 扩展版与 `gitbook2zola`（默认下载校验 SHA-256 的 Release 资产，其中同时含 `zola-sep-audit`；`GITBOOK2ZOLA_FROM_SOURCE=1` 或资产不可用时用 Rust 从当前主题源码构建两个二进制），执行转换、`zola check --skip-external-links`、`build.sh`（Zola 构建、任意深度 `rss.xml`/`feed.xml` 的 `feed.rss` 兼容别名与 Pagefind 索引），最后对构建产物运行阻断式 `zola-sep-audit`（缺二进制直接失败，不再跳过）。

## 可复用工作流 deploy-pages.yml {#deploy-pages}

### 最小工作流

前提：书稿仓库里有 `SUMMARY.md`，且仓库的 **Settings → Pages → Build and deployment → Source** 已设为 **GitHub Actions**。新建 `.github/workflows/deploy.yml`：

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

`uses:` 后的 40 位提交 SHA 是 `v1.3.0` 的发布提交，行尾注释记录对应版本。可复用工作流必须固定到完整提交 SHA，不能写可移动的 `v1` 标签：标签在服务端可以被移动，且会触发 GitHub 代码扫描的 `actions/unpinned-tag` 告警；解析与升级步骤见[主题版本、标签与提交 SHA](#versions)。

提交并推送后，工作流会检出主题、安装固定版本的二进制、转换书稿、检查内链、构建并发布，最后在 Actions 摘要与 `page_url` 输出里给出站点地址。消费方不需要 Rust、Node、Python，也不需要写构建脚本。

调用方作业必须授予 `pages: write` 与 `id-token: write`（部署作业需要），`contents: read` 用于检出；被调用的工作流只申请 `contents: read` 与 `pages: read`，部署作业单独申请 `pages: write` 与 `id-token: write`。

### 输入与输出

| 输入 | 默认值 | 说明 |
| ---- | ------ | ---- |
| `source` | `.` | 包含 `SUMMARY.md` 的目录 |
| `summary` | `SUMMARY.md` | 相对 `source` 的 SUMMARY 路径 |
| `preset` | 空 | 站点预设 JSON：标题、导航、社交链接、编辑链接、语言等 |
| `site-assets` | 空 | 站点级静态资源目录，目录内普通文件按相对路径复制到生成站点 `static/` 根 |
| `language` | `auto` | 默认语言码；`auto` 按站点标题自动判断，预设写了 `default_language` 时以预设为准 |
| `base-url` | 空 | 覆盖 Pages 报告的基础 URL（自定义域名、子路径站点等） |
| `theme-ref` | 空 | 主题修订（分支、标签或提交 SHA）；默认使用定义该工作流版本的提交 |

| 输出 | 说明 |
| ---- | ---- |
| `page_url` | 部署后的站点地址 |

只传想改的输入即可：

```yaml
jobs:
  deploy:
    uses: FreeBSD-Ask/zola-vitepress-theme/.github/workflows/deploy-pages.yml@51e50fd3a4eeb3229c6ea69874b4b32b78e1b00c # v1.3.0
    with:
      preset: deploy/preset.json
      site-assets: static
      language: zh-CN
```

`preset.json` 是普通 JSON，只写站点自己的值：

```json
{
  "title": "FreeBSD 中文手册",
  "site_title": "FreeBSD 中文社区",
  "default_language": "zh-CN",
  "edit_link_pattern": "https://github.com/FreeBSD-Ask/Handbook/edit/main/:path"
}
```

### 工作流做了什么

1. 检出书稿（`fetch-depth: 0`，页面“最后更新于”取自完整 Git 历史；浅克隆会让所有页面落到同一时间）。
2. 解析主题修订：使用 `job.workflow_repository` 与 `job.workflow_sha`，即**调用方固定下来的工作流提交**（`uses:` 中 `@` 后的 40 位 SHA），而不是主题 `main` 的最新提交；传 `theme-ref` 可临时换用其他修订。
3. 调用 `actions/configure-pages` 读取站点 URL，把自定义域名报告的 `http://` 规范为 `https://` 并去掉末尾斜杠。
4. 调用复合 Action `build`：安装固定版本 Zola 0.23.6、Pagefind 扩展版与 `gitbook2zola`，转换书稿、检查内链并执行生成站点的 `build.sh`。
5. 上传 Pages 产物并由 `actions/deploy-pages` 发布。部署步骤关闭了 `deploy-pages` 打包客户端触发的一条 Node.js `DEP0040` 弃用提示（上游未修复）。

### 主题版本、标签与提交 SHA {#versions}

可复用工作流必须以**完整提交 SHA** 引用：`uses: …@<40 位 SHA> # v1.x.y`。GitHub 代码扫描规则 `actions/unpinned-tag` 只接受完整提交 SHA；标签（包括 `v1` 甚至 `v1.x.y`）在服务端都可以被移动，只有提交 SHA 与实际执行的工作流文件一一对应，这是防止供应链替换的唯一不可变引用。

发布流水线（`.github/workflows/release.yml`）维护三类引用：

- `v1.x.y`：标记具体发布的标签，也是解析提交 SHA 的入口；不要直接写进 `uses:`。
- `v1`：移动的主版本标签，每次发布 `v1.x.y` 都会强制移到该版本提交，只为兼容旧引用保留；写 `@v1` 会让工作流在未经本仓库评审的情况下随标签变化，并触发代码扫描告警。
- 提交 SHA：调用方唯一应使用的引用，行尾注释记录对应版本（如 `# v1.3.0`）；只临时换主题版本时传 `theme-ref`。

可复用工作流以仓库路径加 `@提交 SHA` 引用；GitHub Release 与版本标签就是它的正式发布形式（GitHub 没有为可复用工作流提供 Marketplace 上架入口，Marketplace 只收录带根 `action.yml` 的 Action）。

解析并核对某个发布标签的提交 SHA（`commits/<ref>` 对轻量标签与附注标签都适用）：

```sh
gh api repos/FreeBSD-Ask/zola-vitepress-theme/commits/v1.3.0 --jq .sha
# 51e50fd3a4eeb3229c6ea69874b4b32b78e1b00c
```

确认输出与主题仓库 Tags 页面一致，把结果填入 `uses:` 并更新 `# v1.x.y` 注释即可升级；完整步骤见[升级](@/guide/upgrade.md#workflow-pinning)。本文档示例固定为编写时的 `v1.3.0` 提交，新版本发布后同步替换示例中的 SHA 与注释。

发布新版本时，在 Actions 里手动运行 **Release** 工作流并填写版本号（例如 `1.0.1`），或推送一个 `v*` 标签。发布作业会：

- 为 Linux x86_64/aarch64（musl）、macOS x86_64/aarch64、Windows x86_64、FreeBSD x86_64 构建 `gitbook2zola` 预编译包；macOS aarch64 在 Intel 运行器上交叉编译并用 `lipo` 校验架构；
- 生成 `SHA256SUMS`，通过 `actions/attest-build-provenance` 生成 SLSA 构建来源证明；
- 创建或更新 GitHub Release、上传全部资产，并移动主版本标签 `v1`。

`.gitbook2zola-version` 固定消费方默认下载的转换器版本；`scripts/install-gitbook2zola.sh` 按它下载资产并校验 SHA-256，资产缺失或平台不受支持时退出非零，由调用方决定是否从源码编译。

## 复合 Action {#composite-actions}

不想用 GitHub Pages 时，同一套构建逻辑以两个复合 Action 提供：

| Action | 输入 | 输出 |
| ------ | ---- | ---- |
| `.github/actions/build` | `source`、`summary`、`output`、`base-url`、`theme-path`、`preset`、`site-assets`、`language` | `site` 与 `public`：构建产物 `public/` 的绝对路径（两者相同）；`output`：生成站点根（`zola.toml`、`content/`、`public/` 所在目录） |
| `.github/actions/build-multidoc` | `config`、`sources`、`output`、`base-url`、`site-config`、`site-assets`、`theme-path` | `site` 与 `public`：构建产物 `public/` 的绝对路径（两者相同）；`output`：生成的站点源码根 |

`theme-path` 指向主题检出目录（默认 `themes/zola-vitepress-theme`，对应[子模块](#submodule-main)）。Vercel、Netlify 或任何 CI 都可以这样复用：

```yaml
- uses: actions/checkout@v7
- uses: actions/checkout@v7
  with:
    repository: FreeBSD-Ask/zola-vitepress-theme
    path: .theme
- id: build
  uses: ./.theme/.github/actions/build
  with:
    base-url: https://example.com
    preset: deploy/preset.json
{% raw %}
# ${{ steps.build.outputs.site }} 就是要发布的目录（已含 Pagefind 索引）
{% endraw %}
```

`output` 为空时生成站点落在 `RUNNER_TEMP` 下，避免与检出目录重叠（转换器拒绝与 `--source` 重叠的输出目录）。

## 多书聚合 deploy-multidoc.yml {#multidoc}

多书仓库的布局是 `docs.json`（书目清单）、`sources/`（每本书一个子模块）、`site.toml`（站点配置）、`static/`（站点资源）与 `themes/zola-vitepress-theme`（主题子模块）。调用方式：

```yaml
name: Sync and deploy
on:
  push:
    branches: [main]
  schedule:
    - cron: "*/30 * * * *"
  workflow_dispatch:
permissions:
  contents: write
  statuses: read
jobs:
  deploy:
    uses: FreeBSD-Ask/zola-vitepress-theme/.github/workflows/deploy-multidoc.yml@51e50fd3a4eeb3229c6ea69874b4b32b78e1b00c # v1.3.0
    with:
      base-url: https://doc.bsdcn.org
```

`uses:` 同样固定到发布提交 SHA，行尾注释记录版本（写法与[主题版本、标签与提交 SHA](#versions) 相同）。固定的 SHA 约束可复用工作流文件本身；多书站点的主题代码来自仓库内的 `themes/zola-vitepress-theme` 子模块，仍由 sync 阶段按 `.gitmodules` 的 `branch = main` 跟随上游 `main`，所以日常主题更新不需要修改这个 SHA。

| 输入 | 默认值 | 说明 |
| ---- | ------ | ---- |
| `base-url` | 必填 | 部署站点的绝对 URL |
| `deploy` | `true` | 是否把生成的站点源码推送到部署分支；`false` 只构建 |
| `deploy-branch` | `zola-site` | Vercel 构建的部署分支 |
| `theme-path` | `themes/zola-vitepress-theme` | 仓库内主题子模块路径 |
| `docs` | `docs.json` | 书目清单路径 |
| `site-config` | `site.toml` | 项目配置路径 |
| `site-assets` | `static` | 复制到生成站点 `static/` 根的资源目录 |

工作流分三个阶段：

1. **sync**（仅 `main`）：初始化子模块，逐个读取 `.gitmodules` 的 `branch` 并检出远端同名分支；指针有变化时提交并推送回 `main`。配置的分支在远端不存在时回退到远端默认分支并打印告警。
2. **build**：以 sync 后的提交构建多书站点，直接执行主题子模块的 `scripts/ci-build.sh`（`BUILD_MODE=multidoc`；可复用工作流里的本地复合 Action 按调用方仓库解析，所以不通过 `uses: ./.github/actions/build-multidoc`）安装固定版本工具链、合并书目、检查内链并生成 Pagefind 索引；构建产物与源修订记录作为构件上传。
3. **publish**：把生成的站点源码（不含 `public/`、`.build/` 与主题文件）推送到 `deploy-branch`，主题以 gitlink 记录，由 Vercel 按 `.gitmodules` 初始化。站点内容没有变化且上一次 Vercel 状态不是失败时跳过推送；上一次部署失败时会重新推送以触发重试。

### 子模块必须指定 main {#submodule-main}

聚合仓库的每个内容子模块与主题子模块都应在 `.gitmodules` 里写明分支：

```ini
[submodule "sources/handbook"]
	path = sources/handbook
	url = https://github.com/FreeBSD-Ask/Handbook.git
	branch = main
```

新增子模块时用 `-b main`：

```sh
git submodule add -b main https://github.com/FreeBSD-Ask/Handbook.git sources/handbook
```

已有子模块补写分支：

```sh
git submodule set-branch -b main sources/handbook
git add .gitmodules && git commit -m "子模块跟踪 main"
```

`deploy-multidoc.yml` 的 sync 阶段只认 `submodule.<name>.branch`；没有这个字段时它只能回退到 `origin/HEAD` 并打印告警。对主题子模块来说，`branch = main` 还决定 `git submodule update --remote` 的跟踪目标；对内容子模块来说，它让“每 30 分钟同步上游书稿”明确跟随各仓库的 `main`，不会被默认分支变化带偏。

## 主题仓库自己的 Pages 站点 {#theme-pages}

`https://docs.bsdcn.org/zola-vitepress-theme/` 就是本仓库：`.github/workflows/pages.yml` 直接构建仓库根目录的 `content/`、`zola.toml`、`sass/` 与 `static/`，不检出任何书稿。流程是：

1. 检出本仓库，安装 Rust 工具链、Zola 0.23.6 与 Pagefind 扩展版。
2. 用 `actions/configure-pages` 解析站点 URL（需要仓库已把 Settings → Pages → Build and deployment → Source 设为 GitHub Actions；工作流不使用 `enablement`），`zola check --skip-external-links` 检查内链。
3. `cargo run --release -p xtask -- build --base-url <url>`：Zola 构建、生成 `feed.rss`/`feed.xml` 兼容别名、生成 Pagefind 索引。
4. `zola-sep-audit` 审计构建产物（含 `--strict`），`zola-sep-e2e` 做浏览器验收（控制台零告警/零错误、无失败请求）。
5. 上传 `public/` 并由 `actions/deploy-pages` 发布。

本地构建产物的 Lighthouse CI（`ci.yml`，仅本仓库 CI 使用）在对 `.cache/e2e-site`（本地源构建）启动的本地静态服务器上运行，不会从生产域名拉取资源。

自己维护 Zola 站点的读者可以把这份工作流当作模板，去掉 Rust 相关的审计步骤即可。

## Vercel 部署 {#vercel}

多书聚合站 `doc.bsdcn.org` 由 Vercel 构建部署分支 `zola-site`（`deploy-multidoc.yml` 的 publish 阶段推送）。主题不把 Vercel 配置写死在部署仓里，而是提供生成器与两个薄 shim：

| 文件 | 作用 |
| ---- | ---- |
| `cargo xtask gen-vercel-json` | 从 `static/_headers.pagefind.analytics` 派生安全响应头与 CSP，生成薄 `vercel.json`；`--redirects FILE` 把站点重定向数组注入 `redirects`、`--site-dir` 指定部署分支上的站点目录、`--out` 写入文件（缺省 stdout）。发布时由 `deploy-multidoc.yml` 发布阶段调用，防漂移 |
| `scripts/vercel-install.sh` | `installCommand`：从 `<site>/zola.toml` 的 `theme = "…"` 解析主题目录，安装固定版本 Zola 与 Pagefind 到 `.local/bin` |
| `scripts/vercel-build.sh` | `buildCommand`：调用主题的 `scripts/build-site.sh`；预览部署按环境变量覆写 `base_url` |

部署方生成配置：

```sh
cargo xtask gen-vercel-json --root . --site-dir demo \
  --redirects vercel.redirects.json --out vercel.json
```

生成的 `vercel.json` 字段（与 Vercel 官方 Project Configuration 文档逐项核对）：

| 字段 | 取值 | 说明 |
| ---- | ---- | ---- |
| `$schema` | `https://openapi.vercel.sh/vercel.json` | 官方 schema |
| `framework` | `null` | 官方文档：`null` 即 “Other” preset。Vercel 虽内置 `zola` preset，但这里由 shim 自己安装固定版本工具链并调用 `build-site.sh`，用 `null` 避免框架预设再叠加一层默认构建 |
| `installCommand` / `buildCommand` | `bash ./vercel-install.sh` / `bash ./vercel-build.sh` | 覆盖 Project Settings；`vercel.json` 的优先级高于 Dashboard |
| `outputDirectory` | `demo/public` | 只有该目录内容被静态提供 |
| `cleanUrls` / `trailingSlash` | `true` / `true` | `.html` 结尾 308 去扩展名；无扩展名路径 308 加尾斜杠；带文件扩展名的路径（`/rss.xml`、`/main.css`、`/pagefind/pagefind.js`）不加重定向 |
| `redirects` | 由 `--redirects` 注入 | `permanent: true` 为 308（缺省也是 308），`permanent: false` 为 307；`statusCode` 不能与 `permanent` 同时写；最多 2048 条，`source`/`destination` 最多 4096 字符；`/.well-known` 路径保留，不能重定向 |
| `headers` | 安全头 + 分级缓存 | 见下 |

`headers` 的匹配规则与缓存策略：

- `source` 只匹配 pathname（不含查询串），大小写敏感；`has` 只支持 `header`、`cookie`、`host`、`query`，省略 `value` 表示任意值（官方文档；`has` 在 `vercel dev` 本地不生效，部署后生效）。
- 全站 `/(.*)` 输出 HSTS、X-Content-Type-Options、X-Frame-Options、Referrer-Policy、Permissions-Policy 与 CSP（与主题 `_headers.pagefind.analytics` 同源，`script-src` 不含 `'unsafe-inline'`）。
- `/main.css`、`/css/(.*)`、`/js/(.*)` 用 `has: [{ "type": "query", "key": "h" }]` 匹配 Zola `get_url(cachebust=true)` 生成的 `?h=<哈希>`，命中时 `public, max-age=31536000, immutable`；`/fonts/(.*)` 30 天；`/logo.svg`、`/favicon.ico` 7 天。
- `/pagefind/index|fragment|filter/(.*)` 的文件名带内容哈希（如 `zh-cn_1b599f3.pf_index`），长缓存 immutable；`/pagefind/wasm.(.*)` 7 天；`pagefind-entry.json` 与 `pagefind.js` 文件名固定，`max-age=0, must-revalidate`。
- HTML 页面：`public, max-age=0, s-maxage=600, stale-while-revalidate=86400`。Vercel 在只看到 `Cache-Control` 一个缓存头时，会读取并剥离 `s-maxage`/`stale-while-revalidate`/`stale-if-error`（CDN 缓存 600 秒、浏览器每次回源校验）；这是官方文档描述的行为，不需要再加 `CDN-Cache-Control`。

预览部署的 `base_url`：`vercel-build.sh` 在 `VERCEL_ENV` 非空且不等于 `production` 时，用 `VERCEL_BRANCH_URL`（分支稳定域名）回退 `VERCEL_URL`（本次部署域名）覆盖 `base_url`；两者都不含 scheme（官方 System Environment Variables 文档），脚本补 `https://`。生产部署保留生成站点 `zola.toml` 里的 `base_url`。自定义环境的 `VERCEL_ENV` 同样报告 `preview`，因此也走预览域名；需要区分时看 `VERCEL_TARGET_ENV`。

部署分支与子模块：Vercel 对 Git 仓库做浅克隆（官方文档：`--depth=10`），并初始化 gitlink 子模块。`deploy-multidoc.yml` 推送到 `zola-site` 的树只含 `demo/`、`vercel.json`、两个 shim 与只记录主题 gitlink 的 `.gitmodules`；两个 shim 从 `demo/zola.toml` 的 `theme = "…"` 解析主题目录，不硬编码主题目录名。页面日期在 GitHub Actions 构建时已写入 front matter，Vercel 侧不需要完整 Git 历史。Vercel 不保证在构建之间保留 `.local/bin`，`vercel-install.sh` 每次按平台下载并校验 SHA-256（已安装且版本正确时直接复用）；构建不安装 Node、Bun 或 Rust。

校验：`cargo xtask check-headers --vercel <vercel.json>` 比对 Vercel 配置与主题 `_headers.pagefind.analytics` 的关键安全头与 CSP 来源（可多不可少）。主题仓库的 `ci.yml` 下载聚合站固定提交的 `vercel.json` 供该检查使用，CI 环境缺失即失败；聚合站的 `vercel.json` 发生变化时同步更新 `ci.yml` 中固定的提交 SHA。

## Cloudflare Pages 的预览部署 {#cloudflare-preview}

Cloudflare Pages 会给每个分支/PR 生成不同的 `pages.dev` 地址，`zola.toml` 里写死的 `base_url` 会让预览站的资源与链接指向生产域名。官方推荐的写法是把构建命令改成：

```sh
if [ "$CF_PAGES_BRANCH" = "main" ]; then zola build; else zola build --base-url "$CF_PAGES_URL"; fi
```

本主题的 `scripts/build-site.sh` 只接受一个 `--base-url`，可以在 CI 里包一层：

```sh
if [ "$CF_PAGES_BRANCH" = "main" ]; then
  PATH="$PWD/.local/bin:$PATH" sh scripts/build-site.sh .
else
  PATH="$PWD/.local/bin:$PATH" sh scripts/build-site.sh . --base-url "$CF_PAGES_URL"
fi
```

## PR 预览站 {#pr-preview}

合并前评审文档变更时，可以用 `rossjrw/pr-preview-action` 给每个 PR 生成独立预览地址：

{% raw %}

```yaml
- uses: actions/checkout@v7
- id: build
  uses: ./.theme/.github/actions/build
  with:
    base-url: https://example.com/pr-preview/pr-${{ github.event.number }}/
- uses: rossjrw/pr-preview-action@v1
  with:
    source-dir: ${{ steps.build.outputs.site }}
```

{% endraw %}

`steps.build.outputs.site` 已经是 `public/` 的绝对路径。预览地址带 PR 编号；合并到 `main` 后预览自动清理。`ci-build.sh` 目前没有 `--drafts` 透传，需要草稿构建时请在书稿侧自行处理。

## GitLab Pages 与 Codeberg Pages {#gitlab-codeberg}

- **GitLab Pages**：产物目录必须名为 `public`，`.gitlab-ci.yml` 里用 `GIT_SUBMODULE_STRATEGY: recursive` 检出主题子模块；Zola 版本通过 `ZOLA_VERSION` 环境变量指定，CI 会下载对应 release 二进制。
- **Codeberg Pages**：用 Woodpecker CI，产物推送到 `pages` 分支；自定义域名需要把 `.domains` 文件放在 `static/` 里，Zola 会把它复制到 `public/`。
- **安全响应头**：GitLab/Codeberg 不能用 `_headers` 文件；需要在 CI 或托管平台配置里单独设置 HSTS、X-Content-Type-Options、X-Frame-Options 等，与主题 `static/_headers` 的指令集保持一致（`cargo xtask check-headers` 可作比对基准）。
- **GitHub Pages**：GitHub Pages 同样不读取 `_headers`，反而会把它当普通静态文件原样发布（例如 `/_headers` 可以直接下载）。主题仓库自己的 `pages.yml` 在上传前删除 `public/_headers*`；自建流水线也应在部署前删掉这些模板，并在 Cloudflare（Transform Rules / Worker）或前置代理注入同名响应头。

## 常见问题 {#faq}

**Pages 部署失败或站点 404**：确认仓库 Settings → Pages 的 Source 是 GitHub Actions，并且调用方工作流授予了 `pages: write` 与 `id-token: write`。自定义域名下项目站点位于 `https://<域名>/<仓库名>/`，`base_url` 必须与之一致。

**部署后的链接指向错误域名或路径**：`actions/configure-pages` 报告的是 Pages 的基础 URL；使用自定义域名或反向代理时传 `base-url` 覆盖。工作流会自动把 `http://` 改成 `https://` 并去掉末尾斜杠。

**页面“最后更新于”全是同一时间**：克隆用了浅克隆。工作流已经设置 `fetch-depth: 0`；自建流水线也要保留完整历史。

**搜索没有结果或提示索引未生成**：构建后没有运行 Pagefind。中文、日文、泰文必须使用 `pagefind_extended`；转换器生成的 `build.sh` 会优先调用它，缺失时回退标准版并告警。

**`install-gitbook2zola.sh` 下载失败**：当前平台没有对应发布资产或版本号与 `.gitbook2zola-version` 不一致。脚本会校验 SHA-256 并在失败时退出非零；复合 Action 在有 Rust 工具链时回退到源码编译，否则报错并提示需要 Rust。

**子模块更新后工作流仍用旧内容**：确认 `.gitmodules` 写了 `branch = main`，并检查 sync 作业日志里是否有“configured branch unavailable”告警。手动触发工作流（`workflow_dispatch`）可以立即重跑同步。

**代码扫描报 `actions/unpinned-tag`**：调用方把可复用工作流写成了 `@v1` 或 `@v1.x.y`。改为 40 位提交 SHA 并在行尾注释版本，见[主题版本、标签与提交 SHA](#versions)。

**大站构建可选 `hard_link_static`**：Zola 0.23 提供 `hard_link_static = true`，在同文件系统时用硬链接替代复制 `static/` 与 colocated 资源。实测（聚合站 4363 页、2.0 GB 产物，Zola 0.23.6）：关闭 35.5 s / 开启 26.0 s，约 27% 加速，产生 2306 个硬链接，磁盘占用不变（1.4 GB）。对 3000+ 页、字体 29 MB 级别的站点建议开启；主题默认 `false`（需确认源与输出在同一文件系统，否则 Zola 回退为复制）。
