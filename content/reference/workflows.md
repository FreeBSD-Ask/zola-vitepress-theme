+++
title = "工作流与 Action"
description = "deploy-pages.yml、deploy-multidoc.yml、复合 Action、发布流水线与安装脚本的输入输出与行为参考。"
date = 2026-12-22
weight = 4
[extra]
nav_key = "reference/workflows"
edit_path = "reference/workflows.md"
+++

# 工作流与 Action

本仓库在 `.github/` 下提供可复用工作流、复合 Action 与本仓库自己的 CI；`scripts/` 下的安装与构建脚本是它们共用的实现。使用说明见[部署](@/guide/deployment.md)，这一页是参数速查。

<!-- more -->

## 可复用工作流

### deploy-pages.yml

| 项目 | 值 |
| ---- | ---- |
| 触发 | `workflow_call` |
| 运行器 | `ubuntu-24.04` |
| 权限 | 工作流级 `contents: read`；build 作业 `contents: read`、`pages: read`；deploy 作业 `pages: write`、`id-token: write` |
| 并发 | {% raw %}`pages-${{ github.ref }}`{% endraw %}，不取消进行中的部署 |
| 环境 | `github-pages` |

输入：

| 输入 | 类型 | 默认 | 说明 |
| ---- | ---- | ---- | ---- |
| `source` | string | `.` | 包含 `SUMMARY.md` 的目录 |
| `summary` | string | `SUMMARY.md` | 相对 `source` 的 SUMMARY 路径 |
| `preset` | string | 空 | 站点预设 JSON |
| `site-assets` | string | 空 | 复制到生成站点 `static/` 根的目录 |
| `language` | string | `auto` | 默认语言码或 `auto` |
| `base-url` | string | 空 | 覆盖 Pages 基础 URL |
| `theme-ref` | string | 空 | 主题修订（分支、标签或 SHA） |

输出：`page_url`（部署后的站点地址）。

主题修订默认取 `job.workflow_sha`（即被调用的工作流文件所在提交），因此调用方用 `uses: …@<40 位提交 SHA>` 固定后，总是使用该提交对应版本，而不是主题 `main` 的最新提交。构建使用复合 Action `build`，输出目录缺省由复合 Action 落到 `RUNNER_TEMP/zola-site`（可用 `output` 输入覆盖，但不得与书稿源目录重叠），产物上传到 Pages。

### deploy-multidoc.yml

| 项目 | 值 |
| ---- | ---- |
| 触发 | `workflow_call` |
| 运行器 | `ubuntu-24.04` |
| 权限 | 工作流级 `contents: write`；publish 作业另有 `statuses: read` |
| 并发 | {% raw %}`deploy-multidoc-${{ github.repository }}-${{ github.ref }}`{% endraw %} |

输入：

| 输入 | 类型 | 默认 | 说明 |
| ---- | ---- | ---- | ---- |
| `base-url` | string | 必填 | 部署站点的绝对 URL |
| `deploy` | boolean | `true` | 是否推送部署分支 |
| `deploy-branch` | string | `zola-site` | Vercel 构建的分支 |
| `theme-path` | string | `themes/zola-vitepress-theme` | 主题子模块路径 |
| `docs` | string | `docs.json` | 书目清单 |
| `site-config` | string | `site.toml` | 项目配置 |
| `site-assets` | string | `static` | 站点资源目录 |

作业：

1. **sync**（仅 `refs/heads/main`）：检出 `main` 与递归子模块，逐个读取 `.gitmodules` 的 `branch` 并检出 `origin/<branch>`；分支不存在时回退 `origin/HEAD` 并告警。指针变化时以“同步子模块指针”提交并推送回 `main`（最多重试三次，失败时 rebase 后重试）。输出 `revision` 与 `changed`。
2. **build**（`needs: sync`，sync 成功或被跳过时执行）：检出 sync 后的提交，记录 `main`、主题与各子模块的修订；直接执行主题子模块的 `scripts/ci-build.sh`（`BUILD_MODE=multidoc`）构建；上传 `generated-site`（`demo/**`，排除 `public/` 与 `.build/`）与 `source-revisions` 构件。
3. **publish**（`needs: build`，`inputs.deploy` 为真且分支为 `main` 时执行）：把生成的站点源码、`vercel.json` 与只含主题 gitlink 的 `.gitmodules` 提交到部署分支并强制推送。站点内容未变化且上一次 Vercel 提交状态不是 `failure`/`error` 时跳过。

调用方应把 `uses:` 固定到完整提交 SHA；该 SHA 约束工作流文件本身，主题代码来自聚合仓库的 `themes/zola-vitepress-theme` 子模块（sync 阶段按 `branch = main` 更新）。

## 复合 Action

### `.github/actions/build`

| 输入 | 默认 | 说明 |
| ---- | ---- | ---- |
| `source` | `.` | 书稿目录 |
| `summary` | `SUMMARY.md` | SUMMARY 路径 |
| `output` | 空 | 生成站点目录；空则用 `RUNNER_TEMP/zola-site` |
| `base-url` | 空 | 站点 URL |
| `theme-path` | `themes/zola-vitepress-theme` | 主题检出目录 |
| `preset` | 空 | 站点预设 JSON |
| `site-assets` | 空 | 站点资源目录 |
| `language` | `auto` | 默认语言码或 `auto` |

输出：`site` 与 `public` 均为构建产物 `public/` 的绝对路径，`output` 为生成站点根（`zola.toml`、`content/`、`public/` 所在目录）。单步调用 `scripts/ci-build.sh`（`BUILD_MODE=book`）。

### `.github/actions/build-multidoc`

| 输入 | 默认 | 说明 |
| ---- | ---- | ---- |
| `config` | `docs.json` | 书目清单 |
| `sources` | `sources` | 书稿子模块目录 |
| `output` | `demo` | 生成站点目录 |
| `base-url` | 必填 | 站点 URL |
| `site-config` | `site.toml` | 项目配置 |
| `site-assets` | `static` | 站点资源目录 |
| `theme-path` | `themes/zola-vitepress-theme` | 主题检出目录 |

输出：`site` 与 `public` 均为构建产物 `public/` 的绝对路径，`output` 为生成的站点源码根（v1.2.0 起 `site` 从“源码根”统一为可发布目录，旧用法请改用 `output`）。单步调用 `scripts/ci-build.sh`（`BUILD_MODE=multidoc`）。

两个 Action 都会把工具安装到 `RUNNER_TEMP/zvt-bin` 并写入 `GITHUB_PATH`：固定版本 Zola 0.23.6、Pagefind 扩展版 1.6.0、`gitbook2zola`（来自 Release 资产并校验 SHA-256；资产不可用且有 Rust 时回退源码编译，否则失败）。随后执行转换、`zola check --skip-external-links` 与生成站点的 `build.sh`。

## 本仓库的工作流

| 工作流 | 触发 | 内容 |
| ---- | ---- | ---- |
| `ci.yml` | push `main`、PR、手动 | `rust` 作业：fmt、clippy、test、rumdl、覆盖率（单元/集成测试与插桩运行的 `zola-sep-qa` 合并进同一份 lcov，含安装 Zola）、cargo-deny；`site` 作业：缓存、生成资源 `--check`、文案键集、先下载固定提交的聚合站 `vercel.json` 再跑 `check-headers`（CI 缺失时报错而非跳过）、`check-gallery`、`check-min-version`、`guard`、fixture 验收、构建、产物审计（普通与 `--strict`）、本地源 e2e 交互验收、内链检查、Lighthouse CI（对本地静态服务器）、零 JS 验收 |
| `quality.yml` | push `main`/PR（改文档与配置文件时）、每周定时、手动 | `crate-ci/typos` 拼写检查与 `lycheeverse/lychee-action` 外链检查（均固定到提交 SHA） |
| `mutants.yml` | 手动（`package`、`timeout` 输入） | `cargo-mutants` 变异测试，固定 `cargo-mutants 27.1.0`，输入经环境变量校验后传入 |
| `pages.yml` | push `main`、手动 | 构建本仓库的演示与文档站并部署到 GitHub Pages（需先在 Settings → Pages 将 Source 设为 GitHub Actions）；见[主题仓库自己的 Pages 站点](@/guide/deployment.md#theme-pages) |
| `release.yml` | 推送 `v*` 标签、手动（`version` 输入） | 构建各平台 `gitbook2zola`、`SHA256SUMS`、SLSA 来源证明、GitHub Release 与移动主版本标签 `v1`；工具链固定 1.101.0 |
| `workflow-lint.yml` | 改动 `.github/**`、`scripts/**`、`tools/**`、`templates/**` | 用 `bash -n` / `sh -n` 检查全部脚本语法，并检查 Tera 1 反模式与主题自引用路径；用固定版本的 `shellcheck`（0.12.0）与 `actionlint`（1.7.12，自动对 `run:` 脚本跑 shellcheck）做静态检查；`.github/actionlint.yaml` 只忽略 actionlint 1.7.12 尚未收录的 `job.workflow_sha`/`job.workflow_repository` 官方上下文 |
| `deploy-pages.yml` | `workflow_call` | 单书 GitHub Pages 部署 |
| `deploy-multidoc.yml` | `workflow_call` | 多书同步、构建与部署分支发布；构建后运行 `zola-sep-audit`，审计不通过即阻断发布 |

`release.yml` 的构建矩阵：Linux x86_64/aarch64（musl）、macOS x86_64、macOS aarch64（在 `macos-15-intel` 上交叉编译，`lipo` 校验 `arm64`）、Windows x86_64；FreeBSD x86_64 在 Linux 运行器启动的 FreeBSD 14.3 虚拟机中构建。发布作业用作业令牌推送标签，因为检出设置了 `persist-credentials: false`。

## 脚本

| 脚本 | 环境变量 | 行为 |
| ---- | ---- | ---- |
| `install-zola.sh` | `INSTALL_DIR` | 下载固定版本 0.23.6 并校验平台 SHA-256；写入 `GITHUB_PATH`（若存在） |
| `install-pagefind.sh` | `INSTALL_DIR` | 下载 `pagefind_extended` 1.6.0 并校验 SHA-256，安装为 `pagefind_extended`（同时提供 `pagefind` 别名） |
| `install-gitbook2zola.sh` | `INSTALL_DIR`、`GITBOOK2ZOLA_VERSION` | 按 `.gitbook2zola-version`（或指定版本、或最新 Release）下载预编译包，校验 `SHA256SUMS` 并验证 `--version`；平台无资产时退出非零 |
| `build-site.sh` | — | `sh build-site.sh [站点目录 [zola 参数…]]`：`zola build` → 不限深度为每份 `rss.xml` 生成 `feed.rss`/`feed.xml` 兼容别名（`feed.rss`/`feed.xml` 反向补齐，`FEED_RSS_ALIAS=0` 关闭）→ 按构建产物 HTML 是否引用 `js/search.js`、是否加载 GA 脚本（`pagefind.yml` 可显式触发 Pagefind）选择 `_headers` 变体并删除额外模板 → `pagefind_extended`（回退 `pagefind` 并告警） |
| `ci-build.sh` | `THEME_PATH`、`BUILD_MODE`、`SOURCE`、`SUMMARY`、`OUTPUT`、`BASE_URL`、`PRESET`、`SITE_ASSETS`、`LANGUAGE`、`CONFIG`、`SOURCES`、`SITE_CONFIG`、`GITBOOK2ZOLA_FROM_SOURCE` | 两个复合 Action 的共同实现；Release 资产优先（资产同含 `zola-sep-audit`），失败或 `GITBOOK2ZOLA_FROM_SOURCE=1` 时从主题源码构建；单书模式在 `build.sh` 后阻断运行 `zola-sep-audit`；写出 `GITHUB_OUTPUT` 的 `site`（`public/`）与 `output`（站点根） |
| `install-rumdl.sh` | `INSTALL_DIR` | 安装固定版本的 Markdown 检查器 `rumdl`（当前 0.4.4，校验 SHA-256） |

`INSTALL_DIR` 缺省为仓库根目录的 `.local/bin`；相对路径按当前工作目录解析。生成站点自带的 `build.sh` 是 `build-site.sh` 的逐字副本。
