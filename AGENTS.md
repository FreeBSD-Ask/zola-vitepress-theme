# AGENTS.md

本文件为 AI 编码代理（Claude Code、ZCode 等）在本仓库工作时提供指导。开始修改前先读完本文件；涉及模板、配置或安全边界时，以本文件与源码为准，不要凭对 VitePress 的记忆臆测 Zola 行为。

## 项目定位

`zola-vitepress-theme` 是把 FreeBSD 中文社区使用的 VitePress 2 默认主题迁移到 [Zola](https://www.getzola.org/) 的文档/书籍主题，并附带 GitBook（`SUMMARY.md`）→ Zola 转换器。仓库同时是一个可直接构建的演示站点。

- **运行时**：Zola 0.23.6（模板引擎为 Tera 2.4.0）、Sass、原生 ES2020（无打包步骤）、Pagefind 1.x。
- **脚本运行时**：Rust（`tools/` workspace）。仓库不再有 Node.js、Bun 或 Python 脚本：资源生成、fixture 验收、产物审计、GitBook 导入与多书聚合全部是 Rust 二进制。`cargo xtask guard --check` 会拦住任何 Node/Bun/Python 回潮。主题使用者与转换器生成的站点同样零运行时依赖：生成物自带 POSIX `build.sh`，只调用 `zola` 与独立 `pagefind_extended` 二进制（中文、日文、泰文分词只在扩展版提供，标准版 `pagefind` 不切分无空格文本）。
- **演示与文档站**：<https://docs.bsdcn.org/zola-vitepress-theme/>，是纯粹的主题能力演示与部署文档站；`.github/workflows/pages.yml` 直接构建仓库根目录的 `content/`、`zola.toml`、`sass/` 与 `static/`（不再检出任何书稿），经 `xtask build --base-url`、`zola-sep-audit` 与 `zola-sep-e2e` 后发布。
- **许可**：BSD-2-Clause。第三方资源与许可记录在 `THIRD-PARTY-NOTICES.md` 与 `licenses/`。

## 目录结构

| 路径 | 说明 |
| ---- | ---- |
| `theme.toml` | 主题元数据、`min_version`、全部 `[extra]` 默认值与内置中英文界面文案 |
| `templates/` | Tera 页面模板；`components/` 为全局组件，`partials/` 为页面级片段 |
| `sass/` | 主题样式；`sass/vendor/` 是上游无作用域样式表的逐字副本，由脚本同步 |
| `static/` | 运行时资源：`css/fonts.css`、`fonts/`、`js/theme.js`、`js/search.js`、`js/medium-zoom.min.js`、`js/mathjax/` |
| `scripts/` | 统一构建与部署脚本：`build-site.sh`（生成站 `build.sh` 的唯一来源）、`ci-build.sh`（两个复合 Action 与可复用工作流的共同实现）、`install-zola.sh`、`install-pagefind.sh`、`install-gitbook2zola.sh`（`INSTALL_DIR` 可覆盖安装目录）、`install-rumdl.sh`、`no-node-whitelist.txt`（`guard --check` 的逐文件白名单，只减不增） |
| `tools/crates/gitbook2zola` | GitBook → Zola 转换器（生成 `toc.json`、页面 front matter、配置与构建脚本；`--config` 为多书聚合） |
| `tools/crates/gitbook2zola-core` | 转换核心：SUMMARY 解析、多书合并、链接与资源改写、旧书稿修复 |
| `tools/crates/xtask` | 资源生成与校验（`sync-vendor-css`、`build-fonts`、`build-icons`、`check-ui-strings`）、`guard`、`coverage-gate`、`cache`（预算检查与清理）与演示站 `build` |
| `tools/crates/zola-toc` | TOC v1 类型与校验 |
| `tools/crates/zola-sep-qa` | 主题 fixture 验收 |
| `tools/crates/zola-sep-audit` | 构建产物审计 |
| `tools/crates/zola-sep-e2e` | 浏览器验收门（自建 CDP，替代 Playwright） |
| `content/`、`zola.toml`、`toc.json` | 能力演示与部署文档站（主题仓库本身即可构建；含英文译文页面） |
| `presets/` | 站点预设，例如 `presets/freebsd.json` |
| `schema/` | TOC v1、转换器预设 v1 与（历史）站点配置 v1 的 JSON Schema；导入器与主题的数据契约 |
| `docs/contracts/` | GitBook 导入契约与无 Node/Bun 工具链契约；实现与测试的验收依据 |
| `docs/upgrade-playbook.md` | 上游（Zola/Tera/Pagefind）发版后的预演流程与不兼容记录 |
| `docs/performance/` | 运行时性能报告与 SVG 火焰图（`runtime-2026-12-10.md`、`runtime-2026-12-22.md`） |
| `ci/` | `coverage-baseline.toml`：覆盖率棘轮门的基线，只升不降 |
| `tests/parity/` | `manifest.sha256`：1.x TS 转换器删除前的产物逐字节基线 |
| `tools/` | Rust workspace：`zola-toc` 类型、`gitbook2zola-core` 转换核心、`gitbook2zola` CLI、`xtask` 任务入口，以及 QA/审计/浏览器验收二进制 |
| `.github/actions/build`、`.github/actions/build-multidoc` | 单书与多书复合 Action，共用 `scripts/ci-build.sh` |

`public/`、`demo/`、`.cache/`、`node_modules/` 都是构建产物或缓存，已忽略，不要提交。

## 环境与常用命令

本机 Zola 不在 `PATH` 中，二进制位于工作区根目录 `../tools/zola.exe`。在 Git Bash 中可这样运行：

```sh
# 编译 Rust 工具链
cargo build --release --manifest-path tools/Cargo.toml

# 完整构建：zola build → 复制每份 feed.xml 为 feed.rss → Pagefind 索引
PATH="/d/zola-vitepress-theme/tools:$PATH" cargo run --release --manifest-path tools/Cargo.toml -p xtask -- build

# 开发服务器
PATH="/d/zola-vitepress-theme/tools:$PATH" zola serve

# 内部链接检查
PATH="/d/zola-vitepress-theme/tools:$PATH" zola check --skip-external-links

# 生成资源是否与固定上游版本一致（CI 会跑）
cargo run --release --manifest-path tools/Cargo.toml -p xtask -- sync-vendor-css --check
cargo run --release --manifest-path tools/Cargo.toml -p xtask -- build-fonts --check
cargo run --release --manifest-path tools/Cargo.toml -p xtask -- build-icons --check
cargo run --release --manifest-path tools/Cargo.toml -p xtask -- check-ui-strings
cargo run --release --manifest-path tools/Cargo.toml -p xtask -- check-headers   # 响应头一致性
cargo run --release --manifest-path tools/Cargo.toml -p xtask -- check-gallery  # 画廊素材自查
cargo run --release --manifest-path tools/Cargo.toml -p xtask -- check-min-version  # Zola 版本下限
cargo run --release --manifest-path tools/Cargo.toml -p xtask -- check-redirects   # 可选：被删页面必须留重定向入口
cargo run --release --manifest-path tools/Cargo.toml -p zola-sep-qa   # fixture 验收（142 条断言）
cargo run --release --manifest-path tools/Cargo.toml -p zola-sep-audit -- public --config=zola.toml
cargo run --release --manifest-path tools/Cargo.toml -p xtask -- guard --check   # 防 Node/Bun/Python 回潮
cargo run --release --manifest-path tools/Cargo.toml -p xtask -- cache check   # 构建缓存预算（超限退出 1）
cargo run --release --manifest-path tools/Cargo.toml -p xtask -- cache clean   # dry-run；加 --apply 才删除
```

所有 `zola` 命令必须在仓库根目录执行：Zola 会向上查找 `zola.toml`，但 `--output-dir` 与相对路径按当前工作目录解析，`cd tools && zola build --output-dir .cache/e2e-site` 会把产物写到 `tools/.cache/`，随后 `get_url` 因找不到 `main.css` 直接报错（Z-09 实测）；`cargo` 命令则必须 `cd tools`（工具链文件在 `tools/rust-toolchain.toml`）。
`zola-sep-qa` 会生成临时 fixture 站点（`.cache/theme-tests/`），覆盖导航下拉/activeMatch、`outline=false`、侧栏折叠、页脚、首页布局、Badge、SRI 以及转换器的路径/协议防护，并对 fixture 产物运行 `zola-sep-audit` 的同一套规则。

Rust 工具链（`tools/`，P2a/P2b2a）：

```sh
cd tools
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo run -p gitbook2zola -- nav \
  --source ../../freebsd-ask-src --summary SUMMARY.md \
  --book freebsd --output ../tmp/toc.freebsd.json
cargo run -p gitbook2zola -- build \
  --source ../../freebsd-ask-src --summary SUMMARY.md \
  --output ../tmp/site --base-url https://example.com \
  [--book <slug>] [--title <title>] [--force] [--no-git]
```

`nav` 只解析 SUMMARY 并写 TOC v1，不物化 content/static；输出不得位于 `--source` 内，`--check` 用于逐字节比对。`build` 在 `nav` 的解析、诊断、退出码与路径保护之上物化站点：`content/` 页面与 section index、TOML front matter（`nav_key`、`edit_path`、按 SUMMARY 行号交错的 `prev`/`next`）、根 `toc.json`、`zola.toml`、`pagefind.yml` 与 `build.sh`（依次执行 `zola build`、把输出树里每一份 `feed.xml` 复制成同目录的 `feed.rss`、调用 Pagefind 建索引）。URL 兼容规则沿用参考转换器：标题自动编号并写显式 `{#id}`、相对 `.md` 链接改写为 `@/…`、`.gitbook/assets` 与 `public/` 及被引用附件复制到 `static/`（`--assets referenced` 是默认值，只复制正文引用；`all` 为全量）、未列入 SUMMARY 的 Markdown 也生成页面（不进入 toc）。原始 HTML 默认按白名单清洗（`--html strict`；`allow` 原样放行）；书稿根有 `LANGS.md` 时生成多语言站点；`--book <slug>` 给内容路径、静态资源目录与导航键加 `<slug>/` 前缀；`--no-git` 关闭来自 Git 提交时间的 `date`/`updated`。非空输出目录必须 `--force`，且只清理本命令生成的条目（`content/`、`static/`、`toc.json`、`zola.toml`、`build.sh`、`pagefind.yml`），不删 `themes/`。

转换器的最小用法：

```sh
cargo run --release --manifest-path tools/Cargo.toml -p gitbook2zola -- build \
  --source ../FreeBSD-Ask \
  --output ../site \
  --base-url https://docs.bsdcn.org \
  --preset presets/freebsd.json \
  --theme-path .
```

`--output` 非空时必须显式加 `--force`；即使带 `--force`，也只删除本命令生成的条目，`themes/` 等其他内容不动。不要把 `--output` 指向仓库根目录、主题目录或任何源码目录。

多文档站点（正式的聚合站是 `FreeBSD-Ask.github.io`；主题的 Pages 只转换单书，不用这个入口）。下面的例子在主题仓库根目录执行，聚合站仓库放在同级目录：

```sh
cargo run --release --manifest-path tools/Cargo.toml -p gitbook2zola -- build \
  --config ../FreeBSD-Ask.github.io/docs.json \
  --sources ../FreeBSD-Ask.github.io/sources \
  --output ../tmp/agg \
  --base-url https://doc.bsdcn.org \
  --theme-path . \
  --site-config ../FreeBSD-Ask.github.io/site.toml \
  --site-assets ../FreeBSD-Ask.github.io/static \
  --force
```

不给 `--config` 时是单书模式（`--source` 加 `--summary`）。`--config` 接受数组或 `{ "docs": [...] }`；`slug` 必须是单段安全字符，`dir` 必须是 `--sources` 下的安全相对路径。`--site-config` 是部署方的 TOML 项目配置（标题、导航、社交链接、统计与可带 `{{docs}}` 的首页正文；主题选项的覆盖写在 `[extra]`，构建器通用透传到生成的 `zola.toml`，Zola 顶层设置可在可选的 `[zola]` 表中按白名单覆盖），`--site-assets` 是部署方的站点静态资源目录（整目录安全复制到生成站点 `static/` 根，拒绝符号链接与越界，不按固定文件名猜图标）；主题仓库不保存站点值。书稿目录缺失时加 `--auto-clone`，构建器按 `docs.json` 的 `repo` 与可选 `branch` 完整克隆（页面的 `date`/`updated` 依赖完整提交历史，不能浅克隆）。每本书的侧栏写到 `toc.doc.<slug>.json`，主题按当前页面顶层目录读取；单文档站点仍使用 `toc.<lang>.json`/`toc.json`。

输出目录非空时必须 `--force`，即使带 `--force` 也只清掉本命令生成的条目（`content/`、`static/`、`.build/`、`zola.toml`、`build.sh`、`pagefind.yml`、`toc.json` 与 `toc.doc.<slug>.json`），不删 `themes/` 或手写的其他 `toc.*.json`；输出不能包含工作目录、主题目录或 `--sources`，也不能落在它们里面。`--site-assets` 不得与生成的 `static/` 目录相等、互相包含；新增目录参数时沿用 `is_same_or_inside()` 校验。

## 模板层（Tera 2）

Zola 的模板引擎就是 Tera，本仓库的 `.html` 模板全部由 Tera 2.4.0 渲染。Zola 0.23 起：

- **宏与 shortcode 已删除**：不要再写 `{% macro %}`、`{% import %}`、`templates/shortcodes/`。可复用标记一律写成全局组件：`{% component name(args) %}…{% endcomponent name %}`，调用 `{{<name args />}}` 或 `{% <name> %}body{% </name> %}`。
- **组件是封闭且卫生的**：只能访问显式参数；需要 `config`、`lang` 时在参数表声明 `@config`、`@lang` 隐式参数。`min_version = "0.23.6"` 正是隐式参数（Tera 2.4.0）的下限，不要下调。
- **组件没有返回值**：需要“取值”时用 `{% set value %}{{<component … />}}{% endset %}` 捕获；不要把可复用逻辑写成输出 `1` 再用 `is containing` 判断的字符串协议，除非确实无法用模板表达式表达，并在旁边注释原因。
- **继承**：页面模板 `{% extends "base.html" %}`，只覆盖 `title`、`description`、`page`、`scripts` 等 block。主题模板内部只能写 `base.html` 这类相对模板名，不能写 `themes/<name>/templates/...`，否则站点无法覆盖。
- **include 与组件**：`include` 共享调用方上下文，适合页面骨架（`partials/document.html`）；有参数边界的局部标记用组件。不要在 `include` 中依赖未声明的隐式变量，新增变量时优先改成组件参数。
- **严格未定义**：访问未定义字段会直接构建失败。先 `is defined`，再用 `default(value=…)` 或 `get(key=…, default=…)`；不要用 `int`/`float` 过滤器传默认值（Tera 2 已移除该用法）。
- **自动转义**：`.html`/`.htm`/`.xml` 默认转义。`| safe` 只允许用于：已经过 `escape_xml` 的 feed 值、Zola 渲染好的 `page.content`/`section.content`、模板作者控制的静态 SVG、或由 `get_url`/`get_page` 等函数返回并已确认安全的 URL。新增 `| safe` 必须在同一行或紧邻注释说明信任来源。
- **JS/CSS 上下文**：Tera 不做上下文相关转义。不要把 `config` 或 `extra` 直接插进 `<script>` 字符串；必须嵌入时用 `json_encode`（Zola 注册的 Tera 过滤器），不要用裸 `{{ }}`。
- **Tera 2 表达式**：优先使用 map 字面量、`...` 展开、切片、三元表达式、列表推导、带过滤器的 `{% set %}…{% endset %}`，而不是反复 `set_global`。`set_global` 只用于跨循环迭代累积状态；在组件内它只影响组件作用域，不会泄漏给调用方。
- **不存在 `include ignore missing`**：可选数据文件用 `load_data(path=…, required=false)`；可选页面/分节用 `get_page`/`get_section` 的 `allow_missing=true`。

## 配置与主题契约

- `theme.toml` 的 `[extra]` 会与站点 `[extra]` **递归合并**，站点标量优先。主题默认值必须保持可被单键覆盖，不要把整张表写死。多书构建器的 `site.toml [extra]` 是通用透传表：未知键与嵌套表原样写入生成的 `zola.toml [extra]`，不要把新主题选项写进转换器白名单才能使用；Zola 顶层设置覆盖走可选的 `[zola]` 表（按白名单校验，`base_url`/`title`/`description`/`default_language`/`theme`/`extra` 不可覆盖；`author` 允许非空字符串）。站点 `author` 供 RSS、Atom、JSON Feed 与 Article JSON-LD 的作者使用，演示站顶层写 `author = "FreeBSD 中文社区"`。
- 演示站 `zola.toml` 与转换器生成的配置要写出主题选项，作为可复制的完整参考；新增选项时三处（`theme.toml`、演示站 `zola.toml`、`templates/components/i18n.html` 的默认表）与 `cargo run -p xtask -- check-ui-strings` 必须同步。主题顶层界面文案默认中性英文，`[extra.i18n.zh-CN]` 是完整中文翻译，其他语言缺翻译时回退英文；模板与脚本不得按语言代码写死文案或分隔符（如外观按钮分隔符取 `appearance_label_separator`）。
- 界面文案的查找顺序是 `extra.i18n.<lang>.<key>` → `extra.<key>` → 模板内置默认表。新增文案键必须同时更新 `templates/components/i18n.html` 的默认表，否则脱离 `theme.toml` 复制模板时会缺键。`templates/anchor-link.html` 由 Zola 以 bare 上下文渲染（只有 `id`/`level`/`lang`，没有 `config`），不能在其中调用 `<t>` 组件。
- `--site-assets <目录>` 把目录内全部普通文件按相对路径安全复制到生成站点 `static/` 根（拒绝符号链接与越界），不按固定文件名猜图标；图标名由 `site.toml [extra]` 的 `logo`/`favicon` 显式指定，多书模式不把任何一本书的图标提升为站点图标。主题名由 `--theme-path` 下 `theme.toml` 的 `name` 读取，不要在各处硬编码 `zola-vitepress-theme`。
- 配置类型必须与 `theme.toml` 默认值一致：Zola 递归合并时**不做联合类型**。字符串默认值不能被子站改成布尔/表（例如 `site_title` 不能写 `false`，要用 `show_site_title = false`；`logo` 不能写表，要用 `logo_dark`/`logo_alt`）。新增选项时先确认默认值类型，需要“关闭/多值”语义就增加独立键。
- 导航条目支持 `items`（下拉/手风琴/溢出分组）、`activeMatch`、`target`、`rel`、`noIcon`；`nav.active` 是唯一实现 activeMatch 与精确路径回退的组件。新增导航形态时同时补 bar、screen、menu 三处标记与样式。
- 顶栏第二行图书分类导航：`[extra] section_nav` 非空时 `partials/section-nav.html` 渲染分类行，`base.html` 同时给 `<html>` 加 `has-section-nav`。第一行的高度一律用 `--vp-nav-bar-height`（恒为 64px）；正文、侧栏与右侧目录的顶部偏移用 `--vp-nav-height`（有第二行时为 64 + 45 = 109px），不要把第一行的尺寸改回依赖 `--vp-nav-height`。带 `link` 的分类渲染为直接链接，其余是复用 `.VPFlyout` 的下拉，不另写脚本。
- 文档布局选项：`outline_level = false` 关闭大纲；`toc.json` 的 `group.collapsed`/`item.collapsed` 控制初始折叠（当前页所在分组自动展开）；`[extra.footer]` 配置后在首页与文档页（含带侧栏的页面）都渲染，页面可用 `[extra] footer = false` 关闭，404 页不显示。
- 布局选项 `sidebar_offset`（`content`/`nav`）与 `nav_title_fit`（`column`/`content`）在 `base.html` 写成 `<html data-sidebar-offset data-nav-title-fit>`，样式在 `sass/_sidebar.scss` 与 `sass/_custom.scss` 按属性选择器分支；站点需要这类布局差异时改主题选项，不要在 `custom_css` 覆盖主题内部类。`sidebar_render`（`full`/`active-chapter`）在 `sidebar.item`/`sidebar.group` 组件内决定是否渲染未激活分支的子项（根分组始终展开，折叠分组靠标题链接可达），给数千页大站裁剪静态侧栏；默认 `full` 与参考站一致。
- TOC 数据用 `group.root: true` 表示 SUMMARY `#` 包装组（主题隐藏其标题行）、`group.link` 表示分组标题入口（`@/…md`，设置后 `items` 可省略）；转换器写这些字段，模板不按标题文字判断。
- 生成站的 `build.sh` 是 `scripts/build-site.sh` 的逐字副本（转换器 `include_str!`、dbtool 从 `--theme` 读取）；部署方直接调用该脚本，不要另写构建流水线。`scripts/install-pagefind.sh` 与 `scripts/install-zola.sh` 支持 `INSTALL_DIR`，默认装到仓库根 `.local/bin`。
- 首页布局：根 section 的 `[extra] layout = "home"` 或 `[extra.hero]` 启用 `partials/home.html`；支持 `hero.name/text/tagline/image/imageAlt/actions` 与 `features[].title/details/icon/link/linkText`。
- Badge 组件仅适用于启用内容模板的页面（`skip_content_templating` 未排除）；书稿页面默认跳过 Tera，需要 Badge 时先在转换器里展开。
- `last_updated_date_style`/`last_updated_time_style` 使用 `Intl.DateTimeFormat` 的 `dateStyle`/`timeStyle`（`none` 表示省略），`last_updated_locale` 为空时用浏览器语言；服务端只输出兜底时间。
- 代码高亮约定：`[markdown.highlighting] style = "inline"`、`add_color_scheme = false`、`data_attr_position = "pre"`。代码块直接作用于 Zola 的 `pre.giallo`，语言标签读 `data-label`（转换器写入原始别名）并回退 `data-lang`，复制按钮由 `static/js/theme.js` 追加。不要改回需要包装 DOM 的方案。
- 主题 Sass 由 Zola **无条件编译**（只要 `themes/<name>/sass` 存在）；站点的 `compile_sass` 只控制站点自己的 `sass/`。README 让使用者写 `false` 是正确的，不要“修正”成 `true`。
- `feed_filenames` 同时是模板名，但 Zola 模板加载器只接受 `html/xml/md/txt/json/ics` 扩展名，无法直接输出 `feed.rss`；本仓库演示站由 `cargo xtask build`、转换器生成的 `build.sh` 负责递归把输出树里每一份 `rss.xml` 复制成同目录的 `feed.rss` 与（尚不存在时）`feed.xml` 兼容副本，不要删除这一步。默认 `feed_filenames` 为 `["rss.xml", "atom.xml", "feed.json"]`（单书转换器为 `["feed.xml", "atom.xml", "feed.json"]`）；`templates/feed.json` 是 JSON Feed 1.1，`feed.json` 不需要历史别名。带日期的页面在第一个顶层段落之后自动插入 `<!-- more -->`，feed 模板因此优先用 `page.summary`。Zola 不把顶层的 `generate_feeds`/`feed_filenames` 继承给 `[languages.*]`，多语言站点必须在每个 `[languages.<code>]` 显式写出这两项（演示站与转换器都已这样写）。
- Pagefind 默认关闭。没有索引时渲染搜索框会产生“点不动的搜索”，演示站、转换器与 Pages 构建才显式开启。本仓库用 `scripts/install-pagefind.sh` 安装独立 `pagefind_extended` 二进制（中文、日文、泰文必须用扩展版），`cargo xtask build` 调用 PATH 上的 `pagefind`；转换器生成的站点由 `build.sh` 优先调用独立 `pagefind_extended` 二进制，只有标准版时退回 `pagefind` 并告警。`pagefind.yml` 的排除选择器不要删。`static/js/search.js` 对 CJK 查询额外取 25 个候选，按精确短语、标题/小节命中与页面长度重排；Pagefind 原生的词级 AND 排序不能直接用于 3000 页以上的中文文档站。
- 字体、图标、vendor CSS 都是生成物：只改 `tools/crates/xtask` 或 `sass/_custom.scss` 等适配层，然后重新生成；不要手改 `sass/vendor/*.scss`、`static/css/fonts.css`、`static/fonts/*`、`static/js/mathjax/*`。
- MathJax 必须本地化：`static/js/mathjax/` 随主题分发，`loader.paths.fonts` 指向本地副本；不要引入 CDN。数学检测会先剔除 `<pre>`/`<code>`，避免 shell 提示符 `$` 误触发，这个逻辑不要简化。
- 多语言使用 Zola 原生 `languages`：当前语言自己的 `[translations]` 不在模板上下文中，因此显示名放 `extra.language_names`，逐语言文案放 `extra.i18n.<lang>`；`hreflang` 只对真实译文输出，回退首页不算译文。`@/` 导航链接缺译文时回退默认语言，任何语言都不存在时隐藏。
- 品牌中立：主题源码与注释不出现 VitePress、Vue 字样。例外仅限仓库/主题名 `zola-vitepress-theme`、npm 包坐标与 tarball URL、`theme.toml [original]`、README/CHANGELOG/content 文档、`docs/contracts/`、`licenses/` 与 `THIRD-PARTY-NOTICES.md`。提交前用 `rg -i "vitepress|vue"` 复核并说明剩余命中。

## 缓存与构建产物治理

目标：`tools/target` 与工作区产物可检查、可清理、可重建，不会无界增长。

- **预算与验收**：`tools/cache-budget.toml` 定义 target 总量、dev/release/llvm-cov 单目录与 release 单产物上限；`cargo xtask cache check` 零违规退出 0，超出任一上限退出 1。判定按字节精确比较，`max_binary_mb` 只检查 release 产物；设置 `CARGO_TARGET_DIR` 时检查该目录。CI 的 `rust` 作业在 `cargo test` 之后运行该检查。
- **清理**：`cargo xtask cache clean [--profile default|dev|coverage|release|all] [--scope target|work|all] [--apply]`，默认 dry-run。`--scope target` 只清理 Cargo 产物（默认 profile 不含 release）；`--scope work` 清理 `.cache/theme-tests`、`.cache/e2e-site`、`public`、`.local`、`node_modules` 与仓库内所有 `.mimosa` 状态目录；任何包含当前运行中 `xtask` 的目录都拒绝删除。
- **编译产物**：`[profile.dev]` 与 `[profile.test]` 都关闭 incremental 且只保留行号表（`cargo test` 之后 `tools/target/debug/incremental` 不应出现）；`[profile.release]` 使用 thin LTO 并 strip debuginfo。修改 profile 后需重新实测 `cache check`。
- **可重建目录**（均在 `.gitignore` 中，不得入库）：`tools/target/`；`.cache/`（`theme-tests` 与 `e2e-site` 为一次性产物，`fonts`/`icons`/`vendor-css` 为带 integrity 校验的下载缓存）；`public/`；`.local/`；`node_modules/`（TS 时代遗留，已无用途）；`.mimosa/`。`zola-sep-qa` 全部断言通过后会自行删除 `.cache/theme-tests`，失败时保留供排查。
- **工具链**：`tools/rust-toolchain.toml` 本地使用 `stable` 通道（Windows gnullvm 没有按版本发布的资产，写死 `1.101.0` 会让 `cd tools && cargo …` 失败）；可复现的精确版本由 CI 与发布工作流的 `toolchain: 1.101.0` 以及 `tools/Cargo.toml` 的 `rust-version = "1.101"` 固定。

## 安全约定

- **信任边界**：站点配置、`toc.json`、`content/` Markdown 由站点作者控制，属于可信输入；但主题仍要避免把配置值直接拼进 HTML/JS 属性或 URL scheme 而不校验。页面 Markdown 允许原始 HTML 是 Zola 的既有能力，不要假装主题能消毒作者内容。
- **输出转义**：默认依赖 Tera 自动转义；`innerHTML` 只允许出现在 Pagefind 摘要渲染处的三处：`static/js/search.js` L113 的 `<textarea>`（RCDATA 上下文，`innerHTML` 仅用于实体解码，元素不会解析）；L300 的 `<template>`（`sanitizeExcerpt` 解析后只重建文本与无属性 `<mark>`）；L396 的 `itemsBox.innerHTML`（只接收 `escapeHtml`/`sanitizeExcerpt` 的输出）。其他 DOM 写入用 `textContent`/`createElement`。新增 `innerHTML` 必须在同一行注释说明信任来源。
- **URL**：外部链接统一 `target="_blank" rel="noopener noreferrer"`；可点击的配置 URL 要限制为 `http(s):`、`mailto:`、根相对或协议相对路径，不要放行 `javascript:`/`data:`/`vbscript:`。转换器已有 `SAFE_EXTERNAL_RE`/`UNSAFE_SCHEME_RE`，新增入口沿用。
- **路径**：转换器所有读写路径都要经过 `resolveInside()` 或等价的目录包含校验；`--force` 的输出目录保护不能删。构建脚本下载的 npm 包必须固定版本；若改动下载逻辑，优先校验 registry 提供的 `dist.integrity`。
- **脚本完整性**：`main.css`、`fonts.css`、`theme.js`、`search.js`、medium-zoom 通过 `get_hash()` 输出 SRI，并用 `cachebust=true`；`extra.integrity = false` 只用于 CDN/代理会改写资源的部署。新增 `<script>`/`<link rel="stylesheet">` 时保持同样处理；不要引入运行时第三方 CDN。
- **CI 权限**：`ci.yml` 只需 `contents: read`；`pages.yml` 需要 `pages: write` 与 `id-token: write`。Actions 与可复用工作流一律固定到完整 commit SHA（行尾注释版本号），不引用可移动标签；checkout 设 `persist-credentials: false`。不要在 PR 工作流中暴露 secrets。

## 修改流程

1. 先读 `README.md`、`CHANGELOG.md` 与相关模板/脚本，再动手；涉及上游行为时，以 `vitepress-src/`（VitePress 2.0.0-alpha.21）与线上站为准，不凭记忆。
2. 修改后至少运行 `zola check --skip-external-links` 与 `cargo xtask build`；涉及生成资源时再跑三个 `--check` 子命令与 `cargo xtask check-ui-strings`；改动模板或脚本时跑 `cargo run -p zola-sep-qa`（fixture 验收）与 `cargo run -p zola-sep-audit -- public --config=zola.toml`（产物审计）。
3. 一次改动只做一件事；新增选项、修复行为、重构分别提交。提交信息用 Conventional Commits、标题用中文简述：`<type>(<scope>): <中文摘要>`，例如 `fix(nav): 修正导航根相对链接的回退`；一行、不加句号，需要时在正文说明“为什么”。（历史提交中无类型前缀的写法不再新增使用。）
4. 直接提交到 `main`；未经用户明确要求不要 push、不要 force。不要提交 `public/`、`demo/`、`.cache/`、日志、截图或临时文件。
5. 行为或配置变化同步更新 `README.md` 与 `CHANGELOG.md`；涉及许可或第三方来源时同步 `THIRD-PARTY-NOTICES.md`。
6. 不要为了“看起来像 VitePress”引入非必要 hack。Zola 没有的运行时能力（Vue 组件、客户端路由、按需编译）应通过静态 HTML/CSS/原生 JS 的等价实现解决；无法等价时在 README 的“与 VitePress 的差异”中明确记录。
