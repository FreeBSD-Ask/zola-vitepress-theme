<!--
  提交前请把不适用的小节删掉，只保留与本次改动相关的部分。
  标题格式：<type>(<scope>): <中文摘要>，例如 fix(nav): 修正导航根相对链接的回退。
-->

## 改动说明

<!-- 这个 PR 解决什么问题。说明"为什么"，不要重复 diff 里已经能看出的"做了什么"。 -->

## 关联 issue

<!-- 例如 Closes #123。没有关联 issue 时写"无"，并说明为什么不需要。 -->

## 验证方式

请勾选实际执行过的项，未执行的在备注里说明原因。

- [ ] `cargo fmt --all --check`（在 `tools/` 下）
- [ ] `cargo clippy --workspace --all-targets --locked -- -D warnings`
- [ ] `cargo test --workspace --locked`
- [ ] `zola check --skip-external-links`
- [ ] 完整构建（`cargo xtask build`）：`zola build` + `feed.rss` 别名 + Pagefind 索引
- [ ] 产物审计（`zola-sep-audit public --config=zola.toml`，含 `--strict`）
- [ ] 主题 fixture 测试（`zola-sep-qa`）
- [ ] 浏览器验收（`zola-sep-e2e --site public`，桌面与移动视口）
- [ ] 生成资源未过期：`sync-vendor-css --check`、`build-fonts --check`、`build-icons --check`
- [ ] 界面文案键集一致：`check-ui-strings`
- [ ] Markdown 检查（`rumdl check .`，或 CI 的 Lint Markdown 步骤）
- [ ] 桌面与移动端各看过受影响页面，控制台无新增消息

## 契约检查

- [ ] 若新增或重命名了界面文案键 / 主题配置项，已同步更新三处：`theme.toml`、演示站 `zola.toml`、`templates/components/i18n.html` 默认表
- [ ] 新配置项的默认值类型可被单键覆盖（字符串默认值没有被当成布尔/表使用）
- [ ] 若改动了模板转义或新增了 `| safe`，已在紧邻注释写明信任来源
- [ ] 若改动涉及 `innerHTML`、`load_data` 路径、可点击 URL 或文件复制，已确认既有防护未被放宽
- [ ] 未手改生成物（`sass/vendor/*.scss`、`static/css/fonts.css`、`static/fonts/*`、`static/js/mathjax/*`、`vpi-simple-icons-*`），而是改 `tools/crates/xtask` 后重新生成
- [ ] 生成站点仍然只调用 `zola` 与 `pagefind`，未引入新的运行时依赖

## 影响面

- [ ] **未**改动页面 URL、尾斜杠策略或锚点 ID 生成规则
- [ ] **未**改动 `theme.toml` 的 `min_version`
- [ ] **未**引入新的 Node/Bun/npm/Python 依赖或脚本（期望保持未勾选）

若上述三项中有被改动或勾选的，请在下方逐条说明影响与迁移方式。

## 文档

- [ ] 行为或配置变化已更新 `README.md`
- [ ] 已在 `CHANGELOG.md` 的"未发布"下添加条目
- [ ] 涉及许可或第三方来源时已更新 `THIRD-PARTY-NOTICES.md` 与 `licenses/`
- [ ] 本次改动无需更新文档（说明原因）

## 备注

<!-- 已知限制、后续计划、需要评审重点看的地方。 -->
