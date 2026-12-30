# 贡献指南

感谢你愿意改进 `zola-vitepress-theme`。本文件说明开发环境、命令、提交规范与不可回退的契约。开始修改前请先读 [AGENTS.md](AGENTS.md)：本文件是它的面向贡献者摘要，冲突时以 AGENTS.md 与源码为准。

## 1. 这个仓库是什么

把 FreeBSD 中文社区使用的文档主题迁移到 Zola，并附带 GitBook（`SUMMARY.md`）→ Zola 的转换器。仓库同时是一个可直接构建的演示站点，`content/` 加 `zola.toml` 就是演示站本身。

许可为 BSD-2-Clause，见 [LICENSE](LICENSE)。第三方资源与许可见 [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md)。

## 2. 开发环境

| 工具 | 版本 | 用途 | 备注 |
| ---- | ---- | ---- | ---- |
| Zola | 0.23.6 或更高 | 构建站点、`zola check`、`zola serve` | 下限由 `theme.toml` 的 `min_version` 固定 |
| Rust | 本地 `stable` 通道（`tools/rust-toolchain.toml`；CI 与发布工作流固定 1.101.0，含 rustfmt/clippy/llvm-tools） | `tools/` workspace 的转换器与工具 | `rustup` 会按该文件自动选择；Windows 本机用 `x86_64-pc-windows-gnullvm`（LLVM 原生） |
| Pagefind | 1.6.0 `pagefind_extended` | 搜索索引 | 中文必须用扩展版，标准版不切分无空格文本 |

`zola` 与 `pagefind_extended` 都是独立二进制，解压后放进 `PATH` 即可。Windows 上本机 `zola.exe` 常放在工作区根目录 `../tools/`，Git Bash 用法：

```sh
PATH="/d/zola-vitepress-theme/tools:$PATH" zola build
```

### 工具链：纯 Rust，不依赖 Node/Bun/Python

构建、测试、审计、转换与部署全链路只用到 Rust、`zola` 与 `pagefind_extended`。仓库已冻结 [无 Node 工具链契约](docs/contracts/no-node.md)，并由 `cargo xtask guard --check` 在 CI 里拦住任何 Node/Bun/Python 回潮：白名单逐行相等，工作流里不得出现 `setup-node`/`setup-bun`/`bun run`/`npm`，生成的 `build.sh` 只能调用 `zola` 与 `pagefind`。

**新增贡献不要引入 Node/Bun 依赖、`node_modules` 假设或 `.mjs`/`.ts` 脚本**；新脚本一律写成 Rust，放在 `tools/crates/` 下。

## 3. 常用命令

### 3.1 常用命令

```sh
# 编译工具链
cargo build --release --manifest-path tools/Cargo.toml

# 完整构建：zola build → feed.rss 别名 → Pagefind 索引
cargo run --release --manifest-path tools/Cargo.toml -p xtask -- build

# 开发服务器与链接检查
zola serve
zola check --skip-external-links

# 生成资源是否与固定上游版本一致
cargo run --release --manifest-path tools/Cargo.toml -p xtask -- sync-vendor-css --check
cargo run --release --manifest-path tools/Cargo.toml -p xtask -- build-fonts --check
cargo run --release --manifest-path tools/Cargo.toml -p xtask -- build-icons --check

# 界面文案键集一致性
cargo run --release --manifest-path tools/Cargo.toml -p xtask -- check-ui-strings

# 主题 fixture 测试（生成临时站点并断言，136 条）
cargo run --release --manifest-path tools/Cargo.toml -p zola-sep-qa

# 产物审计：外联、缺失资源、alt、SRI、锚点、标题层级
cargo run --release --manifest-path tools/Cargo.toml -p zola-sep-audit -- public --config=zola.toml

# 防 Node/Bun/Python 回潮
cargo run --release --manifest-path tools/Cargo.toml -p xtask -- guard --check

# 覆盖率棘轮门与供应链门
cargo llvm-cov --workspace --locked --lcov --output-path lcov.info
cargo run --release --manifest-path tools/Cargo.toml -p xtask -- coverage-gate --lcov lcov.info
cargo deny check
```

### 3.2 Rust workspace

```sh
cd tools
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked

# TOC v1
cargo run -p gitbook2zola -- nav \
  --source ../../freebsd-ask-src --summary SUMMARY.md \
  --book freebsd --output ../tmp/toc.freebsd.json

# 生成站点
cargo run -p gitbook2zola -- build \
  --source ../../freebsd-ask-src --summary SUMMARY.md \
  --output ../tmp/site --base-url https://example.com [--force]
```

`cargo clippy` 使用 `-D warnings`，警告即失败。workspace 设置 `unsafe_code = "forbid"`，不要用 `unsafe` 绕过问题。

### 3.3 工具链子命令

`cargo xtask --help` 列出全部子命令；`tools/.cargo/config.toml` 里的别名让 `cargo xtask` 直接可用（在 `tools/` 目录下执行）：

```sh
cargo xtask sync-vendor-css --check   # vendor 样式表是否与上游一致
cargo xtask build-fonts --check       # 字体与 fonts.css 是否与固定版本一致
cargo xtask build-icons --check       # 图标样式表是否与固定版本一致
cargo xtask check-ui-strings          # 界面文案键集一致性
cargo xtask guard --check             # 防 Node/Bun/Python 回潮
cargo xtask guard --self-test         # 证明上面的门真的会拦住回潮
cargo xtask coverage-gate --lcov lcov.info   # 覆盖率棘轮门
cargo xtask cache check               # 构建缓存预算（tools/target；超限退出 1）
cargo xtask cache clean               # 默认 dry-run；--apply 才删除，--scope work 清理工作区产物
cargo xtask build                     # zola build + rss.xml/feed.rss 别名 + pagefind
```

缓存治理（`AGENTS.md`“缓存与构建产物治理”一节有完整目标与验收标准）：`tools/cache-budget.toml` 是 `tools/target` 的预算；`cache clean` 默认只清理 dev/coverage 产物（不含 release），`--scope work` 清理 `.cache/theme-tests`、`.cache/e2e-site`、`public`、`.local`、`node_modules` 与 `.mimosa` 状态目录，`--scope all` 两者都清。任何包含当前运行中 `xtask` 的目录都不会被删除。CI 在 `cargo test` 之后运行 `cache check`。

两个独立二进制负责验收与审计：

```sh
cargo run --release -p zola-sep-qa                          # fixture 站点 + 136 条断言
cargo run --release -p zola-sep-audit -- public --config=zola.toml   # 产物审计
```

对应关系见 [docs/contracts/no-node.md](docs/contracts/no-node.md) 的“迁移映射”表，命令名以该表为准。

## 4. 提交规范

采用 Conventional Commits，标题仍用中文简述（与 AGENTS.md 的“修改流程”一致）：

```gitcommit
<type>(<scope>): <中文摘要>
```

| type | 用于 |
| ---- | ---- |
| `feat` | 新增主题能力或配置项 |
| `fix` | 修正渲染、转换、构建行为 |
| `docs` | README、CHANGELOG、契约文档 |
| `refactor` | 不改变行为的重构 |
| `test` | fixture、断言、回归 |
| `build` | 构建脚本、生成资源流程 |
| `ci` | 工作流、门禁 |
| `chore` | 其余杂项 |

要求：

- 一次提交只做一件事。新增配置项、修复行为、重构分别提交。
- 标题一行，不加句号。需要解释时写正文，说明"为什么"而不是重复 diff。
- 直接提交到 `main`。未经用户明确要求不要 push、不要 force push。
- 不要提交 `public/`、`demo/`、`.cache/`、`node_modules/`、`tools/target/`、日志、截图或临时文件。

两种写法都不改变“一行、中文、不加句号”的要求；`type` 与 `scope` 取上表与仓库目录名，历史提交里没有前缀的标题不必回溯修改。

## 5. 必须同步更新的位置

新增或重命名界面文案键、主题配置项时，以下位置**必须同时更新**，否则 `check-ui-strings` 或构建会失败：

1. `theme.toml` 的 `[extra]` 默认值（含 `extra.i18n.en` 与 `extra.i18n.zh-CN`）
2. 演示站 `zola.toml` 的 `[extra]`（作为可复制的完整参考）
3. `templates/components/i18n.html` 的模板内置默认表

新配置项还必须检查默认值类型：Zola 递归合并 `[extra]` 时不做联合类型，字符串默认值不能被站点改成布尔或表。需要"关闭/多值"语义时增加独立键（例如 `show_site_title` 而不是把 `site_title` 写 `false`）。

行为或配置变化同步更新 `README.md` 与 `CHANGELOG.md`；涉及许可或第三方来源时同步 `THIRD-PARTY-NOTICES.md` 与 `licenses/`。

## 6. 主题契约要点

以下约束不可回退，细节见 AGENTS.md 的"模板层（Tera 2）"与"配置与主题契约"两节。

- **Tera 2 没有宏与 shortcode**：可复用标记写全局组件（`{% component %}` / `{{<name />}}`），不要写 `{% macro %}`、`{% import %}`，不要建 `templates/shortcodes/`。
- **严格未定义**：访问未定义字段会让构建失败。先 `is defined`，再用 `default(value=…)` 或 `get(key=…, default=…)`。
- **自动转义**：`| safe` 只允许用于已 `escape_xml` 的 feed 值、Zola 渲染好的 `page.content`/`section.content`、模板作者控制的静态 SVG、已确认安全的 URL 函数返回值。新增 `| safe` 必须在紧邻注释说明信任来源。
- **JS/CSS 上下文**：不要把 `config` 或 `extra` 直接插进 `<script>`，必须嵌入时用 `json_encode`。
- **代码高亮**：`[markdown.highlighting] style = "inline"`、`add_color_scheme = false`、`data_attr_position = "pre"`；样式直接作用于 `pre.giallo`，不要改回需要包装 DOM 的方案。
- **Sass 编译**：主题 Sass 由 Zola 无条件编译（只要 `themes/<name>/sass` 存在）；站点 `compile_sass` 只控制站点自己的 `sass/`。
- **`feed.rss` 别名**：Zola 模板加载器不接受 `.rss` 扩展名，`public/feed.xml` → `public/feed.rss` 由 `cargo xtask build` 与生成的 `build.sh` 完成，不要删除这一步。
- **Pagefind**：中文必须用 `pagefind_extended`，`pagefind.yml` 的排除选择器不要删。
- **品牌中立**：主题源码与注释不出现 VitePress、Vue 字样。例外仅限仓库/主题名、npm 包坐标、`theme.toml [original]`、README/CHANGELOG/content、`docs/contracts/`、`licenses/`、`THIRD-PARTY-NOTICES.md`。提交前用 `rg -i "vitepress|vue"` 复核并说明剩余命中。
- **生成物不要手改**：`sass/vendor/*.scss`、`static/css/fonts.css`、`static/fonts/*`、`static/js/mathjax/*`、`vpi-simple-icons-*` 都是生成物，改生成脚本后重新生成。
- **不要为“看起来像 VitePress”引入 hack**：Zola 没有的运行时能力用静态 HTML/CSS/原生 JS 等价实现，无法等价时写进 README 的“与 VitePress 的差异”。

## 7. 安全边界

- 站点配置、`toc.json`、`content/` Markdown 属于站点作者控制的可信输入；主题仍不得把配置值未校验地拼进 HTML/JS 属性或 URL scheme。
- 可点击的配置 URL 只允许 `http(s):`、`mailto:`、根相对或协议相对路径，不放行 `javascript:`、`data:`、`vbscript:`。
- 转换器的所有读写路径必须经过目录包含校验（`resolveInside()` 或等价实现），`--force` 的输出目录保护不能删。
- 不要跟随符号链接复制资源；`ensureAsset` / `ensureStaticFile` / `ensurePublic` 的 `realpath` 校验不得放宽。
- `innerHTML` 只允许出现在 Pagefind 摘要渲染处，且必须先经白名单清洗（只保留无属性的 `<mark>`）；其他 DOM 写入用 `textContent` / `createElement`。
- 新增 `<script>` / `<link rel="stylesheet">` 时保持 `get_hash()` + SRI + `cachebust=true`。
- 构建脚本下载的包必须固定版本并校验摘要。CI 权限保持最小：`ci.yml` 只需 `contents: read`。

如果你发现的是安全漏洞，不要开公开 issue，按 [SECURITY.md](SECURITY.md) 报告。

## 8. 评审要求

以下改动需要维护者复核（CODEOWNERS 见 [.github/CODEOWNERS](.github/CODEOWNERS)）：

| 改动范围 | 原因 |
| ---- | ---- |
| 页面 URL、锚点 ID 生成规则 | 会让 3000+ 页的外部链接与搜索结果失效 |
| `theme.toml` 的 `min_version` | 直接影响所有主题使用者的 Zola 版本下限 |
| `templates/` 的转义与 `\| safe` 用法 | 直接关系 XSS 面 |
| 安全边界（路径、scheme、符号链接） | 已有防护不得回退 |
| 第三方资源与 `licenses/` | 许可合规 |
| `.github/workflows/` 与权限 | 供应链与凭据边界 |
| `docs/contracts/` 与 `schema/` | 数据契约，改动会波及转换器与外部工具 |

评审时请说明：改动的动机、对现有站点的影响、如何验证（跑了哪些命令）、是否触碰 URL/锚点/`min_version`。

## 9. 提问前

先读 README 的“与 VitePress 的差异”、`docs/contracts/gitbook.md` 的“实现状态”与“明确不做”、`docs/performance/`。这三处已覆盖大多数“为什么和 VitePress 不一样”的疑问。仍然不清楚再开 issue，并在 issue 中写出 Zola 版本、主题 commit、复现命令。
