+++
title = "升级"
description = "主题版本策略、发布标签与提交 SHA 固定、theme-ref 临时修订，以及子模块与生成资源的升级步骤。"
date = 2026-12-22
weight = 5
[extra]
nav_key = "guide/upgrade"
edit_path = "guide/upgrade.md"
+++

# 升级

## 版本与标签

| 引用 | 性质 | 用途 |
| ---- | ---- | ---- |
| 提交 SHA | 不可变 | 调用方唯一应写入 `uses:` 的引用；完整 40 位，与执行的工作流文件一一对应，GitHub 代码扫描 `actions/unpinned-tag` 只接受这种形式 |
| `v1.x.y` | 发布标签 | 标记具体发布；用于解析并核对提交 SHA，不直接写进 `uses:` |
| `v1` | 移动的主版本标签 | 每次发布 `v1.x.y` 时强制移到新版本提交，仅为兼容旧引用保留；可移动，会触发代码扫描告警 |

发布由 `.github/workflows/release.yml` 完成：手动运行并填写版本号，或推送 `v*` 标签。流水线会构建各平台的 `gitbook2zola` 预编译包、生成 `SHA256SUMS` 与构建来源证明、创建 GitHub Release，并把主版本标签移到新版本提交。变更内容记录在 [CHANGELOG.md](https://github.com/FreeBSD-Ask/zola-vitepress-theme/blob/main/CHANGELOG.md)。

<!-- more -->

## 工作流方式：固定到提交 SHA {#workflow-pinning}

调用方工作流用完整提交 SHA 引用可复用工作流，行尾注释记录对应版本：

```yaml
jobs:
  deploy:
    uses: FreeBSD-Ask/zola-vitepress-theme/.github/workflows/deploy-pages.yml@51e50fd3a4eeb3229c6ea69874b4b32b78e1b00c # v1.3.0
```

不要写 `@v1` 或 `@v1.x.y`：标签可以被移动，工作流会在未经调用方评审的情况下改变；GitHub 代码扫描的 `actions/unpinned-tag` 规则只接受完整提交 SHA，写标签会产生告警。需要临时验证某个分支、标签或提交时，给调用加上 `theme-ref`：

```yaml
jobs:
  deploy:
    uses: FreeBSD-Ask/zola-vitepress-theme/.github/workflows/deploy-pages.yml@51e50fd3a4eeb3229c6ea69874b4b32b78e1b00c # v1.3.0
    with:
      theme-ref: main
```

`theme-ref` 只影响 `deploy-pages.yml` 的主题检出，不改变工作流文件本身；`deploy-multidoc.yml` 的主题代码来自仓库的 `themes/zola-vitepress-theme` 子模块，由 sync 阶段按 `branch = main` 更新。要更换工作流版本，按下面的步骤替换 `@` 后的提交 SHA 与行尾注释。

升级步骤：

1. 阅读 [CHANGELOG.md](https://github.com/FreeBSD-Ask/zola-vitepress-theme/blob/main/CHANGELOG.md) 与 GitHub Release，选定目标版本 `vX.Y.Z`。

2. 解析并核对发布标签的提交 SHA（`commits/<ref>` 对轻量标签与附注标签都适用）：

   ```sh
   gh api repos/FreeBSD-Ask/zola-vitepress-theme/commits/v1.3.0 --jq .sha
   # 51e50fd3a4eeb3229c6ea69874b4b32b78e1b00c
   ```

   把 `v1.3.0` 换成目标版本，确认输出与仓库 Tags 页面一致；也可以用 `git ls-remote https://github.com/FreeBSD-Ask/zola-vitepress-theme.git refs/tags/<版本>` 复核。

3. 修改调用方工作流 `uses:` 的 40 位 SHA 与行尾 `# vX.Y.Z` 注释，提交并推送。

4. 手动运行一次调用方工作流（`workflow_dispatch`）确认构建与发布通过；推送后代码扫描会重新分析。

## 子模块方式

站点把主题作为子模块（`themes/zola-vitepress-theme`，`branch = main`）时，升级就是更新子模块指针：

```sh
git submodule update --remote themes/zola-vitepress-theme
git add themes/zola-vitepress-theme
git commit -m "升级主题子模块"
```

要固定到某个发布而不是跟随 `main`：

```sh
git -C themes/zola-vitepress-theme fetch --tags
git -C themes/zola-vitepress-theme checkout v1.3.0
git add themes/zola-vitepress-theme && git commit -m "固定主题 v1.3.0"
```

升级后建议在本地完整跑一遍：

```sh
zola check --skip-external-links
sh themes/zola-vitepress-theme/scripts/build-site.sh .
```

## 升级检查清单

- **配置键**：对照[站点配置](@/guide/configuration.md)与 `theme.toml` 的默认值。Zola 递归合并主题 `[extra]`，但不会做联合类型合并；新增选项请使用独立键。
- **界面文案**：如果站点覆盖了 `[extra.i18n.<lang>]`，新增文案键会回退到主题默认值；需要完整翻译时补上缺失的键。主题仓库自身用 `cargo run -p xtask -- check-ui-strings` 校验键集。
- **生成资源**：字体、图标与 vendor CSS 是生成物。升级主题后不要手改 `sass/vendor/`、`static/css/fonts.css`、`static/fonts/` 或 `static/js/mathjax/`；需要重新生成时使用 `cargo run -p xtask -- build-fonts`、`build-icons`、`sync-vendor-css`。
- **转换器**：工作流与 `scripts/install-gitbook2zola.sh` 按 `.gitbook2zola-version` 下载固定版本的预编译二进制。升级主题后如果转换器版本变化，工作流会自动下载新版本并校验 SHA-256；从源码构建时使用同一个 `Cargo.toml` 版本。
- **浏览器验收**：主题仓库的 CI 会对构建产物运行 `zola-sep-audit`（含 `--strict`）与 `zola-sep-e2e`（控制台零告警/零错误、无失败请求）。升级后若出现控制台提示，先看新版本 CHANGELOG 是否列出了行为变化。
