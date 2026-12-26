# 无 Node 工具链契约（v1）

本文件冻结“构建、部署、测试、浏览器验收全链路不依赖 Node.js/npm/npx/Bun”的目标边界、迁移映射与 CI 防回潮机制。P0 只冻结契约，不修改任何构建脚本；P1 起按映射表逐项替换，替换完成前现状按“过渡期”如实记录。

## 0. 当前状态（2026-12-13）

契约的 P1–P5 已经落地，仓库不再有 Node.js、Bun 或 Python：

| 阶段 | 状态 | 落点 |
| ---- | ---- | ---- |
| P1 `gitbook2zola` Rust CLI（单书 + 多书） | 完成 | `tools/crates/gitbook2zola`；17 本书产物与 1.x 实现逐字节一致，清单见 `tests/parity/manifest.sha256` |
| P2 `xtask` 资源子命令 | 完成 | `tools/crates/xtask`：vendor CSS、字体、图标、文案键集，另有 `guard` 与 `coverage-gate` |
| P3 `zola-sep-qa` / `zola-sep-audit` | 完成 | `tools/crates/zola-sep-qa`（111 条断言）、`tools/crates/zola-sep-audit`（19 条规则 + `--strict`） |
| P4 CI 去 Bun | 完成 | `.github/workflows/ci.yml` 与 `pages.yml` 只用 Rust 工具链；部署仓 `sync_deploy.yml` 改用 Rust 构建器 |
| P5 删除 TS/Bun 脚本 | 完成 | `bin/`、`package.json`、`bun.lock`、`build.ts` 已删除；`AGENTS.md`、`README.md`、`CONTRIBUTING.md` 改写为 Rust 命令 |

仍然在计划内的一项：**浏览器验收的无障碍扫描**。`zola-sep-e2e`（自建 CDP 客户端，替代 Playwright）已经落地并在 CI 运行（控制台零告警、无失败请求），但 axe-core 扫描仍是人工/临时步骤，尚未进 CI。构建、部署、测试、审计、浏览器验收五条链路已经零 Node/Bun/Python。

## 目标边界

**允许的运行时与工具**：

| 工具 | 版本 | 用途 |
| ---- | ---- | ---- |
| Zola | 0.23.6（以 `theme.toml` 的 `min_version` 为准） | 站点构建、`zola check`、`zola serve` |
| Rust stable | 版本由 `rust-toolchain.toml` 固定（P1 创建） | 导入器、`xtask`、QA/审计二进制 |
| Pagefind | 1.6.0（独立二进制） | 搜索索引，构建后执行；`scripts/install-pagefind.sh` 按平台下载并校验 sha256，不再有 Node 包装器 |
| WebDriver | 由验收环境提供，版本随 CI 镜像 digest 锁定 | 浏览器端到端验收（当前由自建 CDP 客户端 `zola-sep-e2e` 实现，无需 WebDriver） |
| axe-core | 固定版本，由验收环境注入 | 无障碍扫描 |

**禁止出现在构建、部署、测试、浏览器验收中的**：Node.js、npm、npx、Bun、Playwright、Lighthouse，以及任何以 `node_modules/` 为运行前提的工具。

**判定标准**：把 `node`、`npm`、`npx`、`bun` 从构建机的 `PATH` 中移除后，下列命令仍能全部成功：

- 生成站点：`zola build`（把输出树中每份 `feed.xml` 复制为同名 `feed.rss` 别名，并执行 `pagefind --site public`）；
- 校验站点：`zola check --skip-external-links`；
- 测试主题：QA 二进制生成 fixture 站点并断言；
- 审计产物：审计二进制检查外联、缺失资源、alt、SRI、锚点；
- 浏览器验收：WebDriver + axe-core，不经过 Playwright。

主题使用者与导入器生成的站点属于**运行时零依赖**范围：站点自带 POSIX `build.sh`，只调用 `zola` 与 `pagefind`。生成物本身不依赖 Node API；Pages 与 Vercel 的部署链路现在也都只安装官方独立二进制，“生成物不依赖 Node”与“部署不依赖 Node”已经一致。

## 现状盘点（历史记录）

> 以下是 2026-12-13 迁移完成前的快照，保留以便追溯；当前状态以本文开头的状态表为准。下面列出的 `package.json`、`bun.lock`、`bin/*.ts`、`build.ts` 均已删除。

以下位置当时仍依赖 Bun，全部标注为“过渡期”：

| 位置 | 现状 | 状态 |
| ---- | ---- | ---- |
| `package.json` | `scripts` 由 `bun run` 调用；其中 `serve`/`check` 的实际命令是 `zola serve`/`zola check`，`build`/`audit`/`test` 才走 Bun 脚本。`devDependencies` 含 `pagefind` 1.6.0（npm 包） | 过渡期 |
| `bun.lock` | 锁定上述 Bun 依赖；CI 用 `bun install --frozen-lockfile` 安装 | 过渡期 |
| `build.ts` | 仓库演示站构建入口：`zola build` → `feed.rss` 别名 → `pagefind`，由 `bun run build` 调用 | 过渡期 |
| `bin/gitbook2zola.ts` | `#!/usr/bin/env bun`，使用 `Bun.spawnSync` 调 `git log` | 过渡期 |
| `bin/build-multidoc-demo.ts` | `#!/usr/bin/env bun`，用 `Bun.spawn` 逐本调用转换器 | 过渡期 |
| `bin/sync-vendor-css.ts` | `#!/usr/bin/env bun`，用 Bun 的 `$` 解压固定 npm tarball | 过渡期 |
| `bin/build-fonts.ts` | 同上，字体子集重建 | 过渡期 |
| `bin/build-icons.ts` | 同上，Simple Icons 图标样式生成 | 过渡期 |
| `bin/check-ui-strings.ts` | `#!/usr/bin/env bun`，界面文案键集校验 | 过渡期 |
| `bin/test-theme.ts` | `#!/usr/bin/env bun`，生成 fixture 站点并断言 | 过渡期 |
| `bin/audit-build.ts` | `#!/usr/bin/env bun`，审计 `public/` 产物 | 过渡期 |
| `bin/lib/build-script.ts` | 生成的 `build.sh` 模板（内容本身只用 `zola`/`pagefind`，但由 TS 模块导出） | 过渡期 |
| `.github/workflows/ci.yml` | `oven-sh/setup-bun`、`bun install --frozen-lockfile`，以及 5 个 `bun run` 步骤（资源校验、文案键集、fixture 测试、构建、审计） | 过渡期 |
| `.github/workflows/pages.yml` | `setup-bun`、`bun install`、`bun run bin/gitbook2zola.ts`、`bun run bin/audit-build.ts`；站点构建走 `sh build.sh`，但 `pagefind` 来自 `node_modules/.bin` 的 Node 包装器 | 过渡期 |
| `AGENTS.md` | “环境与常用命令”全部以 `bun run` 书写；“脚本运行时：Bun”是现行约定 | 过渡期（P5 改写） |
| `node_modules/` | Bun 安装的开发依赖，已忽略、不入库 | 过渡期 |
| 生成站点（`demo/`、转换器输出） | 无 `package.json`，`build.sh` 只调用 `zola` 与 `pagefind`；但当前 Pages 的 Pagefind 仍是 Node 包装器 | 部分达标：生成物不依赖 Node，部署链路 P1 去 Node |

## 迁移映射（历史计划，已完成）

> 下表与随后的“过渡策略”“CI 防回潮门”小节记录迁移时的计划；P1–P5 已全部落地，现行门禁是 `cargo xtask guard --check`。

| 现有实现（Bun/TS） | 目标（Rust/二进制） | 迁移要点 |
| ------------------ | ------------------- | -------- |
| `bin/gitbook2zola.ts` | `gitbook2zola` Rust CLI（独立 crate，`unsafe_code = "forbid"`） | 行为契约见 [gitbook.md](gitbook.md)；P1 阶段与 TS 版本双跑，比对产物逐字节一致后切换 |
| `bin/build-multidoc-demo.ts` | 同一 CLI 的多书模式（`--config docs.json`） | 合并 `content/`、`static/`，前缀化 `@/` 链接与 toc，重映射旧锚点，生成 `toc.doc.<slug>.json` |
| `bin/sync-vendor-css.ts` | `cargo xtask sync-vendor-css [--check]` | 固定 npm tarball 只作为**数据源**：继续按固定版本 URL 下载并校验 SHA-512，不调用 npm 安装 |
| `bin/build-fonts.ts` | `cargo xtask build-fonts [--check]` | 同上；字体文件与 `fonts.css` 仍为生成物 |
| `bin/build-icons.ts` | `cargo xtask build-icons [--check]` | 同上 |
| `bin/check-ui-strings.ts` | `cargo xtask check-ui-strings` | 校验 `theme.toml`、`zola.toml`、导入器与模板默认表的键集一致 |
| `bin/test-theme.ts` | `zola-sep-qa`（fixture 站点 + 断言） | 只调用 `zola` 二进制与本地 HTTP；不引入浏览器驱动 |
| `bin/audit-build.ts` | `zola-sep-audit`（产物审计） | 解析 HTML/CSS，检查外联、缺失资源、alt、SRI、锚点、大小写 |
| `bun run build` | `cargo xtask build`（或等价的 `zola build && cp … && pagefind`） | 产物与原流程一致 |
| `bun run serve` | `zola serve` | 已无依赖 |
| `bun run check` | `zola check --skip-external-links` | 已无依赖 |

## 过渡策略

- **P0（当前）**：只冻结契约。新增 `schema/` 与 `docs/contracts/`，不改模板、转换器或构建脚本。
- **P1**：`gitbook2zola` Rust CLI 落地（单书 + 多书）。CI 同时跑 TS 与 Rust 版本，diff 产物；不一致即失败。
- **P2**：`xtask` 资源子命令（vendor CSS、字体、图标、文案键集）。`--check` 输出与现有产物一致后切换 CI 步骤。
- **P3**：`zola-sep-qa` 与 `zola-sep-audit` 替换 `bin/test-theme.ts` 与 `bin/audit-build.ts`，覆盖同等断言。
- **P4**：CI 去掉 `setup-bun`、`bun install` 与全部 `bun run` 步骤，改用 Rust 工具链；Bun 只保留为本机临时运行器。
- **P5**：删除 `package.json`、`bun.lock`、`bin/*.ts`、`build.ts`，改写 `AGENTS.md`、`README.md` 与 `CHANGELOG.md`，打开防回潮门。

**白名单规则**（P1 创建白名单文件后生效，P5 收尾；`scripts/no-node-whitelist.txt` 与 `.ci/no-node-frozen.sha256` 当前尚未落地）：替换完成前，CI 允许 `package.json`、`bun.lock` 以及上表列的 TS 脚本存在，但必须逐文件列入 `scripts/no-node-whitelist.txt`。白名单只减不增：

- 新增任何 Node/Bun 依赖（`package.json` 的 `devDependencies` 出现新键，或 `bun.lock` 出现新包）直接失败；
- 实现方式：CI 对 `package.json`、`bun.lock` 计算 SHA-256，与冻结记录比对；改动必须同时更新记录并由维护者复核。加新依赖不是“改一行记录”就能过的事。
- 新增 `.ts`/`.mjs`/`.cjs` 脚本不在白名单内，直接失败。

## CI 防回潮门

以下检查是**目标形态**，在 P1 随白名单文件一起落地；P0 不声称当前可执行。P5 之后为阻断项；P1–P4 期间以“只检查新增文件”的方式先跑，避免现有文件必然失败。路径以仓库根为基准。

**1. 白名单精确到文件**：

```sh
rg --hidden --no-ignore-vcs -i \
  -g '!.git/**' -g '!node_modules/**' -g '!public/**' -g '!demo/**' \
  -g '!.cache/**' -g '!target/**' -g '!build/**' \
  -l '(^|[^A-Za-z0-9_])(bun|node|npm|npx)([^A-Za-z0-9_]|$)|node_modules' . \
  | sed 's|^\./||' | sort > actual.txt
diff -u scripts/no-node-whitelist.txt actual.txt
```

白名单文件（P1 创建；下面是过渡期示例，不是当前仓库的完整命中，禁止直接当作已冻结清单）：

```gitignore
.github/workflows/ci.yml
.github/workflows/pages.yml
AGENTS.md
CHANGELOG.md
README.md
bin/audit-build.ts
bin/build-fonts.ts
bin/build-icons.ts
bin/build-multidoc-demo.ts
bin/check-ui-strings.ts
bin/gitbook2zola.ts
bin/lib/build-script.ts
bin/sync-vendor-css.ts
bin/test-theme.ts
build.ts
bun.lock
docs/contracts/gitbook.md
docs/contracts/no-node.md
package.json
```

**2. 工作流不得再出现 Node/Bun 安装与执行**：

```sh
if rg -n -e 'setup-node|setup-bun|bun install|bun run|(^|[^A-Za-z0-9_-])npm([^A-Za-z0-9_-]|$)|(^|[^A-Za-z0-9_-])npx([^A-Za-z0-9_-]|$)' \
     -g '.github/workflows/*.yml' .github/workflows; then
  echo 'CI 工作流仍依赖 Node/Bun；见 docs/contracts/no-node.md' >&2
  exit 1
fi
```

**3. 生成站点只允许 `zola` 与 `pagefind`**：

```sh
# build.sh 不得调用其他运行时
if rg -n -e '(^|[^A-Za-z0-9_/-])(node|npm|npx|bun|deno|pnpm|yarn)([^A-Za-z0-9_/-]|$)' demo/build.sh; then
  exit 1
fi

# 产物中不得出现 node_modules 路径
if rg -n -g 'demo/**' -g '!*.map' 'node_modules' demo; then
  exit 1
fi
```

**4. 纯净环境构建**：验收镜像必须预装固定版本的 `zola` 与 `pagefind`，镜像用 digest 固定，并在移除 PATH 中的 `node`/`npm`/`npx`/`bun` 后执行 `sh build.sh`。Dockerfile 与镜像 digest 在 P1 提供；P0 不写一个引用不存在镜像或浮动 tag 的假命令。

**5. 冻结文件哈希**：

```sh
sha256sum package.json bun.lock > .ci/no-node-frozen.sha256
sha256sum -c .ci/no-node-frozen.sha256
```

任何一行失配都必须人工复核：确认是删除依赖（允许）还是新增依赖（拒绝）。

**6. 白名单之外不得新增脚本文件**（`static/js/` 是主题运行时资源，不在检查范围）：

```sh
# bin/ 与仓库根只允许白名单里的 TS/JS 脚本
{ find bin -type f \( -name '*.ts' -o -name '*.js' -o -name '*.mjs' -o -name '*.cjs' \);
  find . -maxdepth 1 -type f \( -name '*.ts' -o -name '*.js' -o -name '*.mjs' -o -name '*.cjs' \); } \
  | sed 's|^\./||' | sort > found-scripts.txt
rg -N '\.(ts|js|mjs|cjs)$' scripts/no-node-whitelist.txt | sort > allowed-scripts.txt
diff -u allowed-scripts.txt found-scripts.txt
```

## 本地开发例外

- 若开发者本机暂时只能用 Bun 跑脚本，Bun 仅作为**本机临时运行器**：产物必须与 CI 的 Rust 工具链产物一致，且不得把 Bun 产物提交进仓库。
- 本地例外不改变 CI 判定：CI 上没有任何 Bun 步骤，白名单之外的痕迹一律失败。
- **移除条件**：P1–P5 完成、防回潮门在 `main` 上连续 4 周全绿、`bin/*.ts` 与 `package.json`/`bun.lock` 已从仓库删除、`AGENTS.md` 与 `README.md` 不再出现 Bun 命令。满足后该例外条款作废，返回本文件顶部删除。

## 供应链

- **版本钉死**：由本项目下载或执行的可执行工具（Zola、Pagefind、转换器与审计二进制）一律写精确版本（不接受范围与 `latest`）；`Cargo.lock` 入库，CI 用 `cargo build --locked`。Rust 工具链由 `rust-toolchain.toml` 固定；浏览器、WebDriver 与 axe-core 由验收镜像的 digest 锁定，不在这里写浮动版本。
- **SHA-256**：下载的二进制与归档（Zola、Pagefind、字体与图标的数据源 tarball）在解压前校验摘要；摘要写在脚本或 CI 配置里，不写“下载后直接执行”。现有的 npm tarball `dist.integrity`（SHA-512）校验保留，只把下载器从 Bun 换成 Rust。
- **SBOM**：每次发布生成 CycloneDX SBOM（`cargo cyclonedx` 或等价工具），与站点归档一起上传，保留至少 90 天。
- **attestation**：发布产物附带构建来源证明（GitHub artifact attestation 或 SLSA provenance），记录 commit、工作流与工具链版本。
- **`cargo deny`**：检查许可证白名单、禁止的依赖、重复版本与来源；配置入库，CI 必跑。
- **`cargo audit`**：每周定时跑一次并随发布跑一次，已知漏洞按严重级别阻断发布。
- **Actions 固定到 commit SHA**（现状已满足）：新增任何 action 必须固定 SHA，不得使用浮动 tag。

## 验收清单（Definition of Done）

- [ ] `rg` 白名单检查通过，`actual.txt` 与 `scripts/no-node-whitelist.txt` 完全一致；P5 后白名单只剩本文档与历史 CHANGELOG。
- [ ] `.github/workflows/*.yml` 中不存在 `setup-node`、`setup-bun`、`bun install`、`bun run`、`npm`、`npx`。
- [ ] 在只有 `zola` 与 `pagefind` 的纯净环境里，演示站与导入器生成的站点都能用 `sh build.sh` 构建成功。
- [ ] 站点构建、`zola check`、测试、审计、浏览器验收全链路在移除 `node`/`npm`/`npx`/`bun` 的 PATH 下运行通过。
- [ ] 仓库中不再存在 `package.json`、`bun.lock`、`node_modules/` 以及任何 TS/MJS 脚本（P5 完成标志）。
- [ ] `AGENTS.md`、`README.md`、`CHANGELOG.md` 的命令示例全部改为 `cargo xtask`、`zola`、`pagefind` 或 Rust 二进制。
- [ ] `cargo deny check`、`cargo audit` 全绿；`cargo build --locked` 可复现。
- [ ] 每次发布附带 SBOM 与 attestation。
- [ ] 同一提交连续两次构建，产物逐字节一致（与 [gitbook.md](gitbook.md) 的确定性要求一致）。
- [ ] 白名单文件本身受 CI 保护：修改它需要与新增依赖同等的复核，不能在功能 PR 里顺手放宽。

## 相关

- [GitBook 导入契约（gitbook.md）](gitbook.md)
- [侧栏数据 schema](../../schema/toc.schema.json)
- [站点配置 schema](../../schema/site.schema.json)
- [仓库规则](../../AGENTS.md)
