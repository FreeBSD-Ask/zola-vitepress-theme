# 更新日志

## 0.2.0 — 2026-12-05

对齐 VitePress 2.0.0-alpha.21 的重构版本。

- 样式基线改为 VitePress 上游样式表的逐字副本（`sass/vendor/`），组件样式按 Vue 作用域语义重新展开，修正 `.VPNavBar .container`、`.VPNavBar.has-sidebar .title`、`VPDoc .aside` 等选择器的越界匹配。
- 暗色代码高亮改用 Zola 原生 `add_color_scheme = false`，删除此前用 `!important` 压制行内 `color-scheme` 的做法。
- 代码块改为直接渲染 Zola 的 `pre.giallo` DOM：行号由 CSS 计数器生成并在横向滚动时固定，语言标签读取 `data-label`/`data-lang`，复制按钮由脚本追加；不再在浏览器里重写整块 DOM。
- 字体：`zh-CN` 正文改为霞鹜文楷屏幕阅读版打头，粗体沿用正文字体栈；不再分发 Noto Sans SC。新增 `bin/build-fonts.ts` 从 npm 包可复现地重建字体与 `fonts.css`。
- 多语言：改用 Zola 原生 `languages`/`translations`，新增 `extra.language_names` 与 `extra.i18n.<lang>`；语言切换器按 VitePress 渲染导航栏浮层、移动端折叠与 `⋯` 菜单三种形态。
- 导航：实现 VitePress 2 的优先级溢出引擎行为（社交链接 → 外观开关 → 语言 → 菜单项），外观开关与浮层交互与上游一致；RSS 只保留一个入口。
- 新增 `bin/build-icons.ts`（Simple Icons 图标样式）、`bin/sync-vitepress-css.ts`（上游样式同步，支持 `--check`）。
- 转换器：生成的 `zola.toml` 更新为新的高亮与多语言配置；代码块追加 `label=` 保留原始语言别名；支持预设中的 `language_names`、`i18n` 与 `analytics_google_loader`。
- 搜索框左缘与正文首字对齐；脚注返回图标与站点配置一致（🔼）。
- 文档与演示站同步更新。

## 0.1.0 — 2026-12-04

首个版本。

- 复刻 FreeBSD 中文社区 VitePress 主题：导航栏、左侧栏、右侧页内目录、文档页脚、404 与移动端导航/侧栏抽屉。
- 移植 `custom.css`：标题渐变、品牌色、OLED 纯黑夜间模式、正文首行缩进、引用块与脚注样式、响应式宽度。
- 打包霞鹜文楷屏幕阅读版与 Noto Sans SC 字体子集，提供 `vitepress` 与 `wenkai` 两套正文字体预设。
- MathJax 数学公式、Giallo 代码高亮、行号与复制按钮、medium-zoom 图片缩放。
- Pagefind 中文搜索界面与 `Ctrl K` 快捷键。
- `bin/gitbook2zola.ts`：读取 `SUMMARY.md`、生成侧栏数据、章节结构、内部链接、资源复制、标题编号与 VitePress 兼容锚点 ID。
- 提供 FreeBSD 中文社区预设与可直接运行的演示站点。
