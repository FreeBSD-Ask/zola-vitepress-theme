# 无 Node 工具链契约（v1）

本文件冻结“构建、部署、测试、浏览器验收全链路不依赖 Node.js/npm/npx/Bun/Python”的目标边界、迁移映射与 CI 防回潮机制。契约于 2026-12-13 全部落地，现行门禁是 `cargo xtask guard --check`。

## 0. 当前状态

仓库不再有 Node.js、Bun 或 Python 参与构建、测试、审计与部署：

| 阶段 | 状态 | 落点 |
| ---- | ---- | ---- |
| P1 `gitbook2zola` Rust CLI（单书 + 多书） | 完成 | [`tools/crates/gitbook2zola`](../../tools/crates/gitbook2zola)；1.x 删除前的产物基线存档在 [`tests/parity/manifest.sha256`](../../tests/parity/manifest.sha256)（仅历史存档，当前正确性由 `zola-sep-qa` 断言校验） |
| P2 `xtask` 资源子命令 | 完成 | [`tools/crates/xtask`](../../tools/crates/xtask)：`sync-vendor-css`、`build-fonts`、`build-icons`、`check-ui-strings`，另有 `guard`、`coverage-gate` 与演示站 `build` |
| P3 `zola-sep-qa` / `zola-sep-audit` | 完成 | `zola-sep-qa`（142 条断言）、`zola-sep-audit`（40 个规则码：37 条默认规则 + 3 条 `--strict` 规则） |
| P4 CI 去 Bun | 完成 | `.github/workflows/ci.yml` 与 `pages.yml` 只用 Rust 工具链；聚合站 `sync_deploy.yml` 改用 Rust 构建器 |
| P5 删除 TS/Bun 脚本 | 完成 | `bin/`、`package.json`、`bun.lock`、`build.ts` 已删除；`AGENTS.md`、`README.md`、`CONTRIBUTING.md` 全部改写为 Rust 命令 |
| P6 浏览器验收 | 完成 | `zola-sep-e2e`（自建 CDP 客户端，替代 Playwright）在 CI 运行：控制台零告警/零错误、无失败请求，并支持 `--interact` 与性能采样 |

仍然在计划内的一项：**无障碍扫描进 CI**。`zola-sep-e2e` 已覆盖控制台与请求，但 axe-core 扫描目前仍是人工/临时步骤（见[外观与无障碍](../../content/showcase/accessibility.md)的验收说明）。构建、部署、测试、审计、浏览器验收五条链路已经零 Node/Bun/Python。

## 目标边界

**允许的运行时与工具**：

| 工具 | 版本 | 用途 |
| ---- | ---- | ---- |
| Zola | 0.23.6（以 `theme.toml` 的 `min_version` 为准） | 站点构建、`zola check`、`zola serve` |
| Rust 1.101.0 | 由 `tools/rust-toolchain.toml` 固定（1.101.0，含 clippy/rustfmt/llvm-tools） | 导入器、`xtask`、QA/审计/浏览器验收二进制 |
| Pagefind | 1.6.0（独立二进制） | 搜索索引，构建后执行；`scripts/install-pagefind.sh` 按平台下载并校验 SHA-256 |
| 浏览器 | 由验收环境提供（`zola-sep-e2e` 自建 CDP，无需 WebDriver） | 浏览器端到端验收 |
| axe-core | 固定版本，人工注入（未进 CI） | 无障碍扫描 |

**禁止出现在构建、部署、测试、浏览器验收中的**：Node.js、npm、npx、Bun、Python、Playwright，以及任何以 `node_modules/` 为运行前提的工具。

**唯一例外（CI 专用）**：主题仓库自身 `ci.yml` 的 Lighthouse CI（`treosh/lighthouse-ci-action`，固定到提交 SHA）用于质量水位门，运行在 `.cache/e2e-site` 的本地静态服务器上；它只属于本仓库的 CI，不进入站点构建、部署链路或消费方运行时，也不为它引入任何 npm 依赖。

**判定标准**：把 `node`、`npm`、`npx`、`bun`、`python` 从构建机的 `PATH` 中移除后，下列命令仍能全部成功：

- 生成站点：`zola build`（对输出树任意深度的 `rss.xml`/`feed.xml` 生成 `feed.rss`/`feed.xml` 兼容别名，并执行 `pagefind_extended --site public`）；
- 校验站点：`zola check --skip-external-links`；
- 测试主题：`zola-sep-qa` 生成 fixture 站点并断言；
- 审计产物：`zola-sep-audit` 检查外联、缺失资源、alt、SRI、锚点与规范规则；
- 浏览器验收：`zola-sep-e2e` 经自建 CDP 客户端，不经过 Playwright。

主题使用者与导入器生成的站点属于**运行时零依赖**范围：站点自带 POSIX `build.sh`，只用 POSIX shell 工具（`cp`/`rm`/`find`/`grep`/`head` 等）、`zola` 与 `pagefind_extended`（缺失时回退 `pagefind` 并告警）。生成物本身不依赖 Node API；Pages 与 Vercel 的部署链路也都只安装官方独立二进制。

## 迁移映射（已完成）

| 原实现（Bun/TS，已删除） | 现实现（Rust/二进制） | 迁移要点 |
| ------------------ | ------------------- | -------- |
| `bin/gitbook2zola.ts` | `gitbook2zola` Rust CLI（独立 crate，`unsafe_code = "forbid"`） | 行为契约见 [gitbook.md](gitbook.md)；P1 阶段与 TS 版本双跑比对逐字节一致后切换 |
| `bin/build-multidoc-demo.ts` | 同一 CLI 的多书模式（`--config docs.json`） | 合并 `content/`、`static/`，前缀化 `@/` 链接与 toc，重映射旧锚点，生成 `toc.doc.<slug>.json` |
| `bin/sync-vendor-css.ts` | `cargo xtask sync-vendor-css [--check]` | 固定 npm tarball 只作为**数据源**：按固定版本 URL 下载并校验 SHA-512，不调用 npm 安装 |
| `bin/build-fonts.ts` | `cargo xtask build-fonts [--check]` | 同上；字体文件与 `fonts.css` 仍为生成物 |
| `bin/build-icons.ts` | `cargo xtask build-icons [--check]` | 同上 |
| `bin/check-ui-strings.ts` | `cargo xtask check-ui-strings` | 校验 `theme.toml`、演示站 `zola.toml`、`templates/components/i18n.html` 默认表的键集一致 |
| `bin/test-theme.ts` | `zola-sep-qa`（fixture 站点 + 断言） | 只调用 `zola` 二进制与本地 HTTP；不引入浏览器驱动 |
| `bin/audit-build.ts` | `zola-sep-audit`（产物审计） | 解析 HTML/CSS，检查外联、缺失资源、alt、SRI、锚点、大小写 |
| `bun run build` | `cargo xtask build`（或等价的 `zola build && cp … && pagefind`） | 产物与原流程一致 |
| `bun run serve` | `zola serve` | 已无依赖 |
| `bun run check` | `zola check --skip-external-links` | 已无依赖 |
| Playwright 脚本 | `zola-sep-e2e`（自建 CDP） | 控制台与失败请求断言；`--interact` 覆盖搜索、外观、抽屉、复制与缩放 |

## CI 防回潮门

现行门禁是 `cargo xtask guard --check`，它按当前实际命中逐行比对 [`scripts/no-node-whitelist.txt`](../../scripts/no-node-whitelist.txt)。规则：

- **白名单只减不增**。删除一个运行时依赖时必须同时删掉白名单里对应的行，门禁才算真的往前走。
- 新增条目必须由维护者显式执行 `cargo xtask guard --write-whitelist` 并 review diff，普通提交无法悄悄把运行时依赖加回来。
- 精确命中的词：`bun`、`node`、`npm`、`npx`、`python`、`python3`、`pip`、`fonttools`、`playwright`（大小写不敏感、按词边界匹配；二进制文件与大于 4 MiB 的文件不参与扫描）。
- 豁免：`static/js/` 是主题运行时资源（MathJax 等第三方 bundle），不参与词扫描；白名单文件自身不参与扫描。

除白名单比对外，`guard` 还检查工作流里不得出现 `setup-node`/`setup-bun`/`bun run`/`npm`/`npx`，生成的 `build.sh` 只能调用 `zola` 与 `pagefind`。`cargo xtask guard --self-test` 用六条篡改负例（六项检查各一条）证明这门真的会拦住回潮（结束后逐字节复原）。

## 供应链

- **版本钉死**：由本项目下载或执行的可执行工具（Zola、Pagefind、转换器与审计二进制）一律写精确版本（不接受范围与 `latest`）；`Cargo.lock` 入库，CI 用 `--locked`。Rust 工具链由 `tools/rust-toolchain.toml` 固定为 `1.101.0`（各工作流同样写 `1.101.0`，不再使用移动的 `stable` 通道）；浏览器与 axe-core 由验收镜像或人工注入的固定版本锁定。
- **SHA-256**：下载的二进制与归档（Zola、Pagefind、字体与图标的数据源 tarball）在解压前校验摘要；摘要写在脚本或 CI 配置里，不写“下载后直接执行”。npm tarball 的 `dist.integrity`（SHA-512）校验保留，下载器是 Rust。
- **SBOM 与 attestation**：发布产物附构建来源证明（`actions/attest-build-provenance`，SLSA provenance），记录 commit、工作流与工具链版本；`gitbook2zola` 发布附 `SHA256SUMS`。
- **`cargo deny`**：检查许可证白名单、禁止的依赖、重复版本与来源；配置在 [`tools/deny.toml`](../../tools/deny.toml)，CI 必跑（在 `tools/` 目录执行）。
- **`cargo audit`**：由 `cargo deny` 的 advisories 检查覆盖；已知漏洞按严重级别阻断。
- **Actions 固定到 commit SHA**：仓库内全部工作流与可复用工作流引用都固定完整提交 SHA（行尾注释版本号），checkout 设 `persist-credentials: false`。

## 验收清单（Definition of Done）

- [x] `cargo xtask guard --check` 通过，实际命中与 `scripts/no-node-whitelist.txt` 完全一致。
- [x] `.github/workflows/*.yml` 中不存在 `setup-node`、`setup-bun`、`bun install`、`bun run`、`npm`、`npx`。
- [x] 在只有 `zola` 与 `pagefind_extended` 的环境里，演示站与导入器生成的站点都能用 `sh build.sh` 构建成功。
- [x] 站点构建、`zola check`、测试、审计、浏览器验收全链路在移除 `node`/`npm`/`npx`/`bun`/`python` 的 `PATH` 下运行通过。
- [x] 仓库中不再存在 `package.json`、`bun.lock`、`node_modules/` 以及任何 TS/MJS 脚本。
- [x] `AGENTS.md`、`README.md`、`CHANGELOG.md` 的命令示例全部使用 `cargo xtask`、`zola`、`pagefind` 或 Rust 二进制。
- [x] `cargo deny check` 全绿；`cargo build --locked` 可复现。
- [x] 发布附带 SLSA 来源证明与 `SHA256SUMS`。
- [ ] axe-core 无障碍扫描进 CI（仍在计划内）。
- [x] 白名单文件本身受保护：修改它需要与新增依赖同等的复核，不能在功能 PR 里顺手放宽。

## 相关

- [GitBook 导入契约（gitbook.md）](gitbook.md)
- [侧栏数据 schema](../../schema/toc.schema.json)
- [站点配置 schema](../../schema/site.schema.json)
- [仓库规则](../../AGENTS.md)
