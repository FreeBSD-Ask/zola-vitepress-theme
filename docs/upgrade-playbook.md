# 上游升级预演手册

本文件规定 Zola（以及 Tera、Pagefind）发布新版本后，本仓库如何在不影响生产的前提下完成升级验证。核心约束：**上游发版后 30 天内完成预演**；预演不通过不升级 `min_version`，生产继续使用已验证版本。

## 1. 为什么需要预演

主题依赖的是 stock Zola 的模板与配置行为，而不是 fork 后的实现。Zola 0.23 已经出现过三类破坏性变更：

| 变更 | 影响 | 主题的应对 |
| ---- | ---- | ---- |
| 宏与 shortcode 被删除 | `{% macro %}`、`{% import %}`、`templates/shortcodes/` 全部失效 | 可复用标记改为 Tera 2 组件（`{% component %}`） |
| 严格未定义 | 访问未定义字段直接构建失败，不再静默输出空 | 全部改为 `is defined` + `default` / `get(default=)` |
| `[markdown.highlighting]` 语义调整 | `style`、`add_color_scheme`、`data_attr_position` 的行为变化 | 代码高亮固定为 `style = "inline"`、`add_color_scheme = false`、`data_attr_position = "pre"` |

这类变更的共同点是：**只读 CHANGELOG 不足以判断影响**，必须用真实书稿构建一次才能看到失败点。预演的目的就是把"发布后才发现"提前到"发布前 30 天"。

## 2. 预演触发条件

- Zola 发布新的 minor 或 major 版本；
- Zola 发布 patch 版本但 CHANGELOG 中出现"breaking""removed""renamed"字样；
- Tera 发布新的 minor 版本（Zola 会跟随升级，Tera 的语义变化会直接反映到模板）；
- Pagefind 发布新的 minor 版本（影响索引格式与查询行为）；
- 距上次预演超过 6 个月（即使上游无新版本，也重新验证一次现有组合）。

预演由维护者发起，不等待用户报告问题。

## 3. 预演准备

```sh
# 1. 从 main 拉出预演分支
git switch -c upgrade/zola-<version> main

# 2. 安装候选版本（不要覆盖系统 PATH 中的稳定版）
mkdir -p .cache/upstream/zola-<version>
# 从 https://github.com/getzola/zola/releases 下载对应平台资产，
# 校验 GitHub Releases 给出的 sha256 后再解压
sha256sum -c zola-<version>.sha256
tar -xzf zola-v<version>-<target>.tar.gz -C .cache/upstream/zola-<version>

# 3. 确认候选版本
.cache/upstream/zola-<version>/zola --version
```

预演分支上不要改 `theme.toml` 的 `min_version`——那是发布配置，只在预演通过后单独提交。候选版本高于当前下限时无需改动任何 `min_version`；只有确认需要新版本特性时，才在预演通过后上调并单独提交。

## 4. 预演清单（按顺序执行，任一步失败即中止）

### 4.1 读变更

- 读 Zola 的 CHANGELOG 与 migration 文档；
- 读 Tera 的 CHANGELOG（Zola 升级通常带来 Tera 升级）；
- 列出所有"removed""renamed""now errors"条目，逐条对照 `templates/` 与 `theme.toml`。

**失败判定**：存在无法在主题内等价替换的移除项（例如某模板函数被删除且无替代）→ 中止，记录到下方"已知不兼容"表，等待上游或改设计。

### 4.2 静态契约检查

```sh
# 宏、import、shortcode 已删除，命中即失败
rg -n '\{%\s*(macro|import)\b|templates/shortcodes/' templates/

# 模板内不得出现自引用主题路径（templates/ 与 static/ 都算），否则站点无法覆盖模板
rg -n 'themes/[^/]+/(templates|static)' templates/

# 严格未定义：抽查 default/get 的用法是否覆盖可选字段
rg -n 'is defined|default\(|get\(' templates/ | wc -l

# 版本相关破坏点（0.23.0 起；候选版本发布说明里出现以下关键字时必须逐项复核）：
# - get_page/get_section 不再接受带语言代码的路径，必须用规范路径 + lang 参数
# - 旧高亮配置键 highlight_code/highlight_theme/extra_syntaxes 已移除，改用 [markdown.highlighting]
# - generate_feed 已改名为 generate_feeds；feed_filenames 必须在每个 [languages.<code>] 显式写出
# - native-tls feature 已移除
# - Tera 过滤器 concat/filter 已移除，as_str 已改名 str
# - anchor-link.html 以 bare 上下文渲染，不能调用 <t> 组件
# - Zola 只把 theme.toml 的 [extra] 合并进站点配置；min_version 等字段仅元数据，
#   不做运行时强制，旧版二进制只会报模板解析错误
```

**失败判定**：任一 `rg` 有命中 → 修正后重跑；修正方式必须是改写模板，不得通过关闭严格检查绕过。

### 4.2.1 文档与实现不一致（v0.23.6 已知）

- `get_section(path=…, metadata_only=true)`：官方文档 `templates/overview.md` 有记载，但 v0.23.6 源码 `components/templates/src/functions/content.rs` 未读取该参数；Tera 对未知 kwargs 静默忽略，模板不会报错但也不会少读数据。升级前不要按文档使用。
- `get_taxonomy_term(kind=…, term=…, include_pages=false)`：文档有记载，v0.23.6 源码 `components/templates/src/functions/taxonomy.rs` 未读取；taxonomies 当前主题也不启用。
- 预演时重新核对这两个参数是否恢复；恢复前继续按现有实现（读完整 section/term）。

### 4.3 最小站点构建

```sh
# 演示站是最小回归集（content/ 下的 Markdown 源码与构建出的 HTML 页，含 404 与英文页）
.cache/upstream/zola-<version>/zola build

# 内部链接与锚点
.cache/upstream/zola-<version>/zola check --skip-external-links
```

**失败判定**：构建非零退出、`zola check` 报告断链或缺失锚点 → 中止。

### 4.4 真实书稿构建

```sh
# 单书：用 Rust 导入器（1.x 产物基线见 tests/parity/manifest.sha256）
cd tools
cargo run -p gitbook2zola -- build \
  --source ../../freebsd-ask-src --summary SUMMARY.md \
  --output ../../tmp/upgrade-site --base-url https://example.com --force

# 用候选版本构建生成站点
cd ../../tmp/upgrade-site
.cache/upstream/zola-<version>/zola build
.cache/upstream/zola-<version>/zola check --skip-external-links
```

**失败判定**：真实书稿（250+ 页、40+ section、数百个本地引用）构建失败或 `zola check` 报错 → 中止，并记录首个错误。单个书稿失败足以阻止升级。

### 4.5 产物审计与 fixture 断言

```sh
cargo run --release -p zola-sep-audit -- ../public --config=../zola.toml
cargo run --release -p zola-sep-qa
```

**失败判定**：外联、缺失资源、`alt` 缺失、SRI 缺失、锚点不可达、标题层级跳级、id 重复任一出现 → 中止。

### 4.6 控制台零消息

在桌面 1440×900 与移动 390×844 两个视口检查 6 类页面（首页、章节首页、正文页、含数学公式页、搜索面板、404）：

- 浏览器控制台消息数必须为 0；
- 失败请求数必须为 0（404 页自身的 404 响应是预期例外）；
- 构建期 `zola build` / `pagefind_extended` 的 stderr 不得出现 warning 或 error。

**失败判定**：出现任何站点自身产生的消息 → 中止。浏览器或驱动自身的提示不计入，但必须记录原因。这一步可以用 `zola-sep-e2e --site public --interact` 自动执行等效检查。

### 4.7 Pagefind 索引

```sh
pagefind_extended --site public
```

检查：索引页数与 HTML 页数一致；中文查询（例如"文件系统""内核模块"）能返回相关结果且不是整页命中。

**失败判定**：索引页数骤降、中文查询退化为整页命中、`pagefind.yml` 的排除选择器失效 → 中止。中文必须用扩展版，标准版不作为替代。

### 4.8 确定性

```sh
# 同一输入连续构建两次，产物逐字节比较
zola build && sha256sum $(find public -type f | sort) > /tmp/build-a.txt
zola build && sha256sum $(find public -type f | sort) > /tmp/build-b.txt
diff /tmp/build-a.txt /tmp/build-b.txt
```

**失败判定**：差异来自主题生成的标记（而非 Pagefind 的时间戳或分片名）→ 中止。若差异确认来自 Pagefind 内部随机性，记录并缩小确定性要求的适用范围，不得直接忽略。

### 4.9 回归测试与链接检查

```sh
cd tools
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

**失败判定**：任何警告或测试失败 → 中止。`clippy` 使用 `-D warnings`，不接受"先合再修"。

## 5. 结论与落地

预演通过后，按以下顺序提交，每步可独立回滚：

1. 更新 `theme.toml` 的 `min_version`（仅在确实需要新版本特性时；能保持则保持）；
2. 更新 `tools/rust-toolchain.toml` 与各工作流固定的 Rust 版本（若涉及 Rust 版本）；
3. 更新 CI 中固定的 Zola 与 Pagefind 版本（`install-action` 的 `tool:` 参数、部署仓的 `install-zola.sh` 校验和）；
4. 在 `CHANGELOG.md` 写明升级原因、验证过的命令、已知行为差异；
5. 更新 `CONTRIBUTING.md` 的“开发环境”依赖表与 `README.md` 的“开发”命令段（两份文档都列出 Zola、Rust、Pagefind 的版本）。

**灰度与回滚**：先合并到 `main`，观察聚合站一次完整构建（`FreeBSD-Ask.github.io`，书目以该仓库 `docs.json` 为准）。若生产构建失败，回滚第 1 与第 3 步即可恢复到已验证版本；不要通过放宽断言来"修好"构建。

## 6. 已知不兼容记录

预演不通过的项记录在这里，避免下次重复调查。

| 上游版本 | 不兼容项 | 结论 | 复核日期 |
| ---- | ---- | ---- | ---- |
| （暂无） | — | — | — |

## 7. 主题使用者升级

本节说明本主题对使用者的兼容承诺。使用者指的是把本仓库作为 `themes/` 安装的站点。

### 7.1 版本下限

- 主题只承诺在 `theme.toml` 的 `min_version`（当前 `0.23.6`）及以上构建。
- 低于 `min_version` 的 Zola 不受支持，构建失败属预期行为。
- `min_version` 上调会在 `CHANGELOG.md` 中单独标注为"破坏性变更"，并说明上调原因。

### 7.2 配置兼容

- `theme.toml` 的 `[extra]` 键**只增不删**。需要废弃某个键时，保留键与默认值至少一个大版本，并在 CHANGELOG 标注"已弃用"。
- 键的**默认值类型不变**。字符串默认值不会被改成布尔或表（Zola 递归合并 `[extra]` 时不做联合类型）。需要"关闭/多值"语义时新增独立键，例如 `show_site_title` 而不是把 `site_title` 设为 `false`。
- 站点 `[extra]` 的单键覆盖始终有效。主题不会把整张表写死在模板里。

### 7.3 产物兼容

- 页面 URL、尾斜杠策略、标题锚点 ID 生成规则属于兼容面。改动会在 CHANGELOG 中标注，并给出旧链接的处理方式。
- 模板输出结构（影响站点自定义 CSS 的选择器）尽量稳定；确需调整时在 CHANGELOG 说明受影响的选择器。

### 7.4 使用者的升级步骤

```sh
# 1. 记录当前主题 commit
git -C themes/zola-vitepress-theme rev-parse HEAD

# 2. 更新主题后先本地构建
zola build && zola check --skip-external-links

# 3. 若启用搜索，重建索引
pagefind_extended --site public

# 4. 桌面与移动端各看一遍首页、正文页、404，控制台应无消息
```

升级后出现构建失败时，先确认 Zola 版本不低于新主题的 `min_version`，再对照 CHANGELOG 的破坏性变更条目；仍无法解决时按 `CONTRIBUTING.md` 第 9 节“提问前”提交 issue，附上 Zola 版本、主题 commit 与完整构建日志。

## 8. 向后兼容的可选手法（aliases / redirect_to）

Zola 原生支持两种重定向机制，主题**默认不启用、不依赖**，生成站与聚合站可按需选用：

- `aliases = ["/old/path/"]`：在页面 front matter 里声明，Zola 为每个别名生成一个跳转页，把旧 URL 301/302 到该页面。适合“改了章节路径但旧链接仍要能打开”的场景。
- `redirect_to = "other-section"`：在分节 `_index.md` 的 front matter 里声明，把整个分节重定向到另一个分节。适合合并/重命名分节。

配套的可选门禁：`cargo xtask check-redirects [--base <ref>] [--content-dir <dir>]` 对比基准分支与当前 HEAD，列出 `content/` 下被删除的 `.md`，要求每个被删页面在当前内容里通过 `aliases` 或 `redirect_to` 留下重定向入口，否则退出 1。主题演示站**默认不启用**该门禁（CI 未调用），生成站与聚合站可在自己的 CI 里按需接入。

## 上游 RFC 观察（Z-10）

Zola `origin/master`（v0.23.6 之后）已合入 RFC 001《Merging page and section》（`rfcs/text/001-page-section.md`，2026-08-20 起），尚未发版。核心变化：

- 内容文件统一产出 `Page`；`_index.md` 文件的 `kind == Section`，并在 `current` 变量里带上 `pages`/`subsections`；`page` 与 `section` 变量保留为别名“几个大版本”。
- `get_section` 继续返回旧 `section` 形状；`get_page` 返回新的 `current` 形状。主题里 `{% set doc = page %}` / `{% set doc = section %}`（`index.html`、`page.html`、`section.html`、`partials/document.html`）过渡期安全，但新代码应优先用 `current`。
- 上游发版后 30 天内按本 Playbook 预演；预演不通过不升 `min_version`。

主题受影响点清单：

| 文件 | 用法 | 预演时需要确认 |
| ---- | ---- | ---- |
| `templates/index.html` / `page.html` / `section.html` | `{% set doc = section/page %}` | `current` 是否能直接替代 |
| `templates/partials/document.html` | `page`/`section` 字段读取 | `current` 是否暴露相同字段 |
| `templates/components/seo.html` | `page`/`section` 分支 | `current.kind` 是否可区分 |
| `templates/components/setting.html` | `page`/`section` 作用域 | 是否仍需 `@page`/`@section` 隐式参数 |
| `templates/partials/breadcrumb.html` | `page is defined` | 是否仍区分 |

升级步骤：检出上游预发布二进制 → `cargo xtask build` → `zola-sep-qa` → `zola-sep-e2e --no-js` 与 `--interact` → `zola-sep-audit --strict`；任一失败不升 `min_version`，在 README“与 VitePress 的差异”记录。
