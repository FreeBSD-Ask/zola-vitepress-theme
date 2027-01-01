+++
title = "常见问题"
description = "主题配置、构建、搜索、部署与子模块的常见故障排查。"
date = 2026-12-22
weight = 5
[extra]
nav_key = "reference/faq"
edit_path = "reference/faq.md"
+++

# 常见问题

## 构建与配置

### 构建报 “Tera error: component … expects …” 或模板语法错误

Zola 版本过低。主题要求 Zola 0.23.6 或更高（Tera 2.4 的组件隐式参数），`theme.toml` 的 `min_version` 即此下限。用 `zola --version` 确认。

<!-- more -->

### Zola 报 “invalid type: boolean, expected a string” 之类的合并错误

Zola 递归合并主题 `[extra]` 时不做联合类型。`site_title`、`logo`、`logo_alt` 等字符串默认值不能覆盖成布尔或表：隐藏站名用 `show_site_title = false`，深色 Logo 用 `logo_dark = "…"`，页脚用 `[extra.footer]` 表。对照[站点配置](@/guide/configuration.md)的类型列。

### 站点自己的 Sass 没生效 / 主题样式没编译

主题的 `sass/` 由 Zola 无条件编译，站点 `compile_sass` 只控制站点自己的 `sass/`。作为主题安装时 `compile_sass = false` 是正确的；如果你想让站点自己的 Sass 生效，把 `compile_sass = true` 并确保站点根有 `sass/main.scss`。

### Badge 或 image 组件原样出现在页面上

页面没有参与 Tera 内容渲染。检查 `zola.toml` 是否设置了 `skip_content_templating`（`gitbook2zola` 生成的站点默认设置为 `["**/*.md"]`）；需要组件时去掉它并自行处理正文里的 {% raw %}`{{`{% endraw %}。或者该站点根本没有安装为 `theme`，而是把模板复制进了站点。

### 代码块没有语言标签

语言标签与复制按钮同在代码块右上角的工具条里（标签在按钮左侧）；标签文本取围栏信息里的 `label=`（如 ```` ```sh,label=sh ````），没有写作别名时回退 Giallo 的语法名。标签读 `data-lang`/`data-label` 需要 `zola.toml` 的 `[markdown.highlighting] data_attr_position = "pre"`。

### MathJax 不加载 / 误加载

主题只在正文检测到公式分隔符时加载 MathJax，并先剔除 `<pre>` 与 `<code>`，所以代码里的 `$` 不会误触发。确认 `math = true`（站点或页面），并检查公式是否写在代码块或行内代码里。

### 页面显示 “搜索索引尚未生成”

只运行了 `zola build`。再运行 `pagefind_extended --site public`，或用 `sh themes/zola-vitepress-theme/scripts/build-site.sh .` 一次完成构建、feed 别名与索引。

### 中文搜索召回整页 / 结果很差

用了标准版 `pagefind`。中文、日文、泰文必须使用扩展版 `pagefind_extended`；`scripts/install-pagefind.sh` 安装的就是扩展版，转换器生成的 `build.sh` 优先调用它。

### favicon 或字体 404

主题只附带 `static/logo.svg`，默认 `favicon = "logo.svg"`。自定义图标请设 `[extra] favicon` 并把文件放到 `static/`；图标 URL 带 Zola `get_url(..., cachebust=true)` 的内容哈希（`?h=`），替换文件会自动换 URL，无需再改 `favicon_version`（该键已废弃，仅为兼容旧配置保留，模板不再读取）。字体由 `static/css/fonts.css` 与 `static/fonts/` 提供，不要手工删除或改名。

### 编辑链接 / 最后更新于不显示

编辑链接需要 `edit_link_pattern`（或按页写入的 `edit_link`）且页面有 `edit_path`（缺省用页面路径）；更新时间需要 front matter 的 `[extra] updated`，转换器从 Git 提交时间生成。浅克隆会让所有页面落到同一时间，工作流与本地克隆都需要完整历史。

### 404 页面没有页脚

这是预期行为：404 不显示站点页脚，也不显示侧栏与大纲。

## 侧栏与导航

### 侧栏高亮不对

`toc.json` 条目的 `key` 必须与页面 `[extra] nav_key` 逐字符一致（v1 写带 `.md` 的相对路径，如 `guide/deployment.md`）。多语言页面写默认语言的逻辑路径，不带 `.en`。

### 侧栏分组默认折叠不生效

当前页位于该分组内时分组会强制展开；确认页面 `nav_key` 在分组的 `keys` 里且不在该分组内。`root: true` 的包装组不参与折叠。

### 顶栏第二行没出现 / 高度不对

`section_nav` 为空数组时不渲染第二行，顶栏高度为 64px；非空时 `<html>` 带 `has-section-nav`，总高度为 109px。不要用 `custom_css` 强行改第一行高度，正文与侧栏的顶部偏移由 `--vp-nav-height` 统一控制。

### 语言切换器不出现

没有配置 `[languages.<code>]`。只要存在至少一个其他语言，切换器就会出现在顶栏、移动端抽屉与 `⋯` 菜单。当前语言的显示名要写在 `[extra.language_names]`，否则会退到语言代码。

## 部署与子模块

### 可复用工作流报 “workflow not found” 或引用无法解析

确认引用路径是 `FreeBSD-Ask/zola-vitepress-theme/.github/workflows/deploy-pages.yml@<40 位提交 SHA>`，仓库公开且该提交属于主题仓库；可用 `gh api repos/FreeBSD-Ask/zola-vitepress-theme/commits/<标签> --jq .sha` 解析并核对。不要退回 `@v1`：移动标签不仅会触发代码扫描的 `actions/unpinned-tag` 告警，还会让工作流随标签移动而改变。解析与升级步骤见[工作流方式：固定到提交 SHA](@/guide/upgrade.md#workflow-pinning)。

### Pages 部署失败

调用方工作流必须授予 `pages: write` 与 `id-token: write`，仓库 Settings → Pages 的 Source 必须是 GitHub Actions。被调用工作流自身只申请 `contents: read` 与 `pages: read`。

### 部署后的站内链接跳到错误路径

`base_url` 与 Pages 实际 URL 不一致。自定义域名或项目站点路径变化时用 `base-url` 输入覆盖；工作流会自动把 `http://` 改为 `https://` 并去掉末尾斜杠。本地构建时用 `--base-url` 或 `zola build --base-url`。

### 子模块没有跟踪 main

`.gitmodules` 缺少 `branch = main`。新增时用 `git submodule add -b main …`；已有子模块用 `git submodule set-branch -b main <path>` 并提交 `.gitmodules`。多书同步工作流只读取这个字段，缺失时回退 `origin/HEAD` 并告警。详见[子模块必须指定 main](@/guide/deployment.md#submodule-main)。

### `install-gitbook2zola.sh` 下载失败

当前平台没有对应发布资产，或 `.gitbook2zola-version` 指向的版本还没有 Release。脚本会打印 Release 地址与源码编译命令；有 Rust 工具链时复合 Action 会自动回退到源码编译。

### 发布流水线的 macOS aarch64 作业

在 `macos-15-intel` 运行器上交叉编译，避免 arm64 托管运行器长时间排队；包步骤用 `lipo -archs` 校验二进制是 `arm64`，并从 `Cargo.toml` 读取版本，而不是在 Intel 上执行 arm64 二进制。

## 排查工具

```sh
zola check --skip-external-links                         # @/ 内部链接与锚点片段（不检查原始 HTML/普通相对链接）
zola-sep-audit public --config=zola.toml --strict        # 产物审计（含相对链接、锚点、SRI、CSS 引用与 feed 结构）
zola-sep-e2e --site public --settle-ms 800               # 本地浏览器验收
zola-sep-e2e --url https://docs.bsdcn.org/zola-vitepress-theme --pages pages.txt  # 线上验收
```
