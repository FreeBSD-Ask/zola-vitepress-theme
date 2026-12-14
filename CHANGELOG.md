# 更新日志

## 未发布

- 工具链全面 Rust 化，仓库不再有 Node.js、Bun 或 Python。资源生成（vendor CSS、字体、图标）、界面文案键集校验、主题 fixture 验收、产物审计、GitBook 导入与多书聚合都变成 `tools/` 下的 Rust 二进制；`ci.yml`、`pages.yml` 与部署仓 `sync_deploy.yml` 只安装 Rust 工具链。契约里的 P1–P5 全部落地，`docs/contracts/no-node.md` 补了状态表。
- 新增 `cargo xtask guard`：白名单逐行相等、工作流禁令、生成脚本纯净度、冻结哈希、脚本清单，以及「Rust 代码里真的去启动 node/npm/bun/python 子进程」的硬规则；自测用三条篡改负例证明门会红（内存快照 + `Drop` 复原，不动别人的未提交改动）。
- 新增 `cargo xtask coverage-gate`：以 `ci/coverage-baseline.toml` 为棘轮基线，workspace 行覆盖率只升不降，每个源文件单独设下限。
- 新增 `zola-sep-qa`：把 fixture 验收从 Bun 脚本移植为 Rust（111 条断言，覆盖导航分组、`outline=false`、折叠侧栏、页脚、首页布局、徽章、SRI、危险协议、多书 TOC、章节侧栏、多语言回退与转换器的路径/scheme 防护）。
- 新增 `zola-sep-audit`：产物审计的 Rust 实现（19 条规则 + `--strict` 的三条规范规则 + `--json` 报告）。与 1.x 实现逐条等价：3372 页实测页数、样式表数、资源引用数、外链媒体数与 13 条错误全部一致，13.6 秒、峰值内存 18 MB。
- 多书聚合落到 `gitbook2zola build --config docs.json`：17 本书产物与 1.x 实现**逐字节一致**（3522 页 / 1633 个静态文件 / 17 份侧栏），清单见 `tests/parity/manifest.sha256`。为此修掉三处根因：SUMMARY 重复条目占槽位、嵌套列表的遍历顺序（先条目后子项）、目录页的 `nav_key` 取源文件名。
- 多书构建恢复站点级品牌资源：`--site-assets` 指定的目录（部署仓的 `static/`）里的 `logo.svg`、`favicon.ico` 会覆盖第一本书与主题的同名文件。此前多书模式把该参数静默忽略，只从 `docs.json` 第一本书的 `static/` 取图标，聚合站因此回落到主题的占位 logo。
- 单书转换器补齐与参考实现的行为差异：书稿后处理（零宽字符、围栏代码块、SUMMARY 链接、锚点规范化）、根索引不带 `nav_key` 与 `weight`、单书 `toc.json` 只写 `groups`、合成 section 的 `no_page` 是布尔值、危险 scheme 在正文里降级为警告、`font_preload` 与 `critical_text`、主题链接与主题源码目录保护。
- 主题自身的规范修复：`<!DOCTYPE html>` 提到首行（此前每个页面前有 7 个空行），`<html>` 不再输出空 `class` 属性。
- 无障碍（WCAG 2.1 AA，明暗两套配色）：品牌色 `#ff0072` 压深为 `#dc0062`（最接近参考粉且达标：白底/白字 4.98:1、浅粉底 4.54:1；原色在浅粉底与按钮底色上只有 3.48–3.82:1），代码高亮改用 `github-*-high-contrast`；焦点环覆盖链接、`role="button"` 的搜索按钮与侧栏箭头；`prefers-reduced-motion` 下停掉过渡；搜索按钮与 404 链接满足「Label in Name」；MathJax 公式与任务列表复选框补上可访问名称。axe-core 4.14.1 对演示站 9 页 × 明暗 2 套共 18 个组合测量，四类违规全部归零。
- 新增 `scripts/install-pagefind.sh`：按平台下载并校验 sha256 的 `pagefind_extended` 独立二进制，不再依赖 npm 包装器。
- 多书站点的图书分类条移入内容列：原本横贯整页、把固定侧栏压低一截，书名（分类条首项）与侧栏头的书名上下重复错位。现在分类条从侧栏右缘开始、与侧栏同排，侧栏从顶栏正下方开始，书名作为侧栏头与它管理的目录顶部对齐。窄屏与单书站点不受影响。
- 修复 60–80rem 的导航重叠：右侧目录尚未出现时，`VPLocalNav`（“此页目录”）仍在文档流里，而顶栏总高度已压回第一行，导致它压在第二行分类条上、两条底边线并排。现在这一段把它的初始位置与吸顶位置都移到分类条下方；≥80rem 与 <60rem 的行为不变。
- 页脚恢复为只显示可选图标、说明与版权：2026-12-12 加进页脚的三态主题开关与社交链接（含 RSS）撤下，避免每个页面底部重复顶栏已有的控件。主题配置、页脚模板与样式同步收口。
- 顶栏搜索框对齐 `book.bsdcn.org`：桌面 309×39、12px 圆角、tint-7 描边加极浅投影，图标靠左、快捷键留在右端；可见文案改为“询问或搜索…”，弹窗标签仍用“搜索”。新增 `search_prompt` 文案键（主题默认、英文与简中三份同步）。
- 撤下侧栏书名行：书名已由顶部第二行分类条与正文面包屑给出，单独一行会把目录整体压到 `book.bsdcn.org` 之下。多书站点的侧栏现在从分类条下方起排，首条目录在 141px，与参考站一致；根组重复项的跳过逻辑保留。
- 首页 H1 与第二行分类条之间补 2rem 顶留白：首页没有面包屑，标题原本离分界线只有 3px；现在与右侧“此页目录”标题、侧栏首条落在同一条水平线。
- 左右目录选中态与 `book.bsdcn.org` 完全一致：左侧 `#fff1f4` 底 + `#ff0072` 字，右侧 `#ffe0e7` 底 + `#ff0072` 字。代价是这两处 14px 文字的对比度只有约 3.1–3.5:1，不再满足 WCAG AA；这是按用户要求保留的视觉一致例外。
- 顶栏 logo + 站名在 ≥90rem 居中于左侧目录列：标题格取侧栏同宽、与侧栏左缘对齐，内容在格内居中（1440px 下中心 x≈252、y≈54.5——以两行顶栏 64+45px 为矩形，跨过 y=64 的第一条分界线），搜索框仍与 H1 左缘对齐。
- 首页侧栏删除每个书目的“开始阅读”冗余行：书目分组标题本身变成指向该书首页的链接；多书站 `toc.json` 的单条目分组按此渲染，其它分组不受影响。
- 无障碍补充：搜索弹窗的 combobox 补 `aria-controls`/`aria-haspopup`，空的 listbox 不再暴露 `role`（有结果时才设置）；弹窗打开时正文与侧栏 `inert`，Tab 限制在弹窗内，关闭恢复焦点；目录下拉层同样把正文设为 `inert`；搜索结果选中/悬停项改用 brand-1 配站点底色（夜间由 3.0:1 提升到约 12:1）。axe-core 复核首页、书籍页、ZFS 章节、手册章节、404、移动端与搜索弹窗（含结果态），明暗两套均无 WCAG A/AA 违规。
- 下线首屏字体内嵌（`critical_font`）。实测（17 本书 3372 页，桌面 1440 与移动 390，Chrome + 慢 4G 模拟）：内联字体**没有减少任何字体请求**（23 → 23），却让每页 HTML 中位从 172 KB 涨到 256 KB（+48.3%）、全站多 0.25 GB，load 事件慢 15–40%。原因是浏览器按整篇文档的文本触发字体加载，内联首屏子集省不下分片请求。数据与后续方向见 `docs/performance/font-inline-eval-2026-12-13.md`。按页子集预加载（`font_preload`）保留。
- 供应链与版本：`cargo-deny`（许可证/漏洞/重复依赖/来源）、`cargo-llvm-cov` 覆盖率门、依赖自动更新；`taiki-e/install-action` 升到 2.91.1，其余 action 保持当前最新版本的 commit SHA。

- 中文搜索重排：CJK 查询额外取前 25 个候选，按原始查询的精确短语、标题/小节命中与页面长度打分，并优先展示命中短语的小节；英文等空格分词语言保持原顺序。Pagefind 按词 AND 匹配时，“文件系统”会命中大量只含“系统”的长页面，重排后在 257 页测试站上前 6 条全部为文件系统章节，“内核模块”能定位到各页对应小节。代价是 CJK 查询首次最多取 25 个 fragment。

- 修复中文搜索：部署与生成的 `build.sh` 改用 `pagefind_extended`。标准版 Pagefind 只在空格处分词，整段汉字会被索引成一个巨型词，中文查询因此召回大量整页、高亮一大片。聚合站 `install-pagefind.sh` 改下载扩展版资产（校验和同步更新），并把扩展版同时挂到 `pagefind` 名下兼容旧脚本；转换器生成的 `build.sh` 优先调用 `pagefind_extended`，只有标准版时告警后退回；README 与 AGENTS.md 补充“中文必须用 extended 构建”的说明。npm 的 `npx pagefind` 默认就是扩展版，本地演示站不受影响。
- 正文样式向 `book.bsdcn.org` 收口：正文链接改为带下划线（1px、偏移 2px，默认 60% 透明度，悬停实色）；引用块左竖线 4px → 2px；图片统一 4px 圆角；页头 Logo 24 → 32px；翻页卡片 12px 圆角、16px 内边距、标题 16px；表格单元格 8px 12px 内边距、表头 500 字重，保留三线表；右侧目录当前项改为浅粉底 + 品牌色 + 600 字重。代码块复制按钮从“悬停出现的图标”改为常驻文字按钮“复制 / 已复制”（28px 高、8px 圆角），启用复制后不再显示语言标签，`copy_code_label` 默认值由“复制代码”改为“复制”。
- 文档页新增面包屑与全站页脚：H1 上方按 `doc.ancestors` 渲染祖先分节（12px，站点根不进入），书首页回退到本书标题；配置 `[extra.footer]` 后，带侧栏的文档页也在最底部渲染通栏页脚（页面级 `[extra] footer = false` 仍可关闭，404 不显示），桌面端页脚层级高于固定侧栏，侧栏与右侧目录补出底部滚动留白。正文里 `alt` 非空、不位于链接内的独立图片会以 `alt` 生成 `figcaption`，`data-no-caption` 可关闭。
- 外观切换改为三态：浅色 / 跟随系统 / 深色。存储值仍是 `light` / `auto` / `dark`，未知值按 `auto`；`auto` 跟随系统并实时响应。顶栏触发按钮展开带勾选的三项菜单，移动端导航屏幕里是三个分段按钮，均支持方向键、Home/End、Escape 与焦点回收。新增 `auto_mode_switch_title`、`light_mode_option`、`auto_mode_option`、`dark_mode_option`、`breadcrumb_label`、`section_nav_label` 六个文案键。
- 顶栏第二行图书分类导航：`docs.json` 的文档可写 `group`（至多 40 字符），构建器据此在生成站点 `zola.toml` 的 `[extra] section_nav` 写入分类、`activeMatch` 与组内书目；单本书的分类直接链接，多本书的分类点击展开书目并高亮当前书。只要有文档分组，第一行不再输出“文档”下拉，未分组文档归入以 `nav_docs_title` 命名的分类；`<html>` 增加 `has-section-nav`，顶栏总高度由 64px 变为 64 + 45 = 109px，第一行继续使用独立的 `--vp-nav-bar-height`。构建后处理同时删除书稿里的零宽空格与 BOM（保留 emoji 组合用的 U+200D），避免它们进入 H1、面包屑与搜索索引。
- 侧栏与右侧目录：书名行与根组首项重复时只保留一个；根组标题识别 “Table of contents”“目录”以及等于书名的情况，均不显示该标题行。右侧目录与移动端“在本页”下拉的条目去掉开头的数字节号（如 `7.2.1 `），`title` 属性保留完整标题。
- 多书站点补“在 GitHub 上编辑此页”：聚合构建原先只认站点级 `edit_link_pattern`，无法表示 17 个分属不同仓库的书，页脚因此始终没有编辑入口。`bin/build-multidoc-demo.ts` 现在按 `docs.json` 的 `repo`（可选 `branch`，缺省 `main`）与页面 `[extra] edit_path` 为每页写入绝对地址 `[extra] edit_link`，主题优先使用该字段、单书站点继续走 `edit_link_pattern`；`branch` 按 git ref 规则校验，`edit_link` 仍经过危险协议过滤。`docs.json` 的 `branch` 字段与页脚契约同步写入文档。
- 侧栏顶部显示当前文档标题：多书站点桌面端隐藏了带站点名的抽屉头部，读者只看得到一堆章节，不知道自己在哪本书里。构建器现在把 `docs.json` 的 `title` 与本书首页写入 `toc.doc.<slug>.json` 的 `title`/`home`，主题在导航列表上方渲染一行书名（`.VPSidebarDocTitle`，链接到本书首页，链接经 `nav.href` 丢弃危险协议）；单书站点没有这两个字段时不渲染，行为不变。`schema/toc.schema.json` 补充字段与模式，主题测试覆盖每本书各自的编辑链接、书名行数据与渲染结果。
- 修复代码块复制按钮位置：按钮与语言标签原本随代码一起横向滚动，滚动长行时会离开右边框、跟着内容向左移，移动端甚至被滚出可视区。`theme.js` 现在把滚动偏移写进 `--giallo-scroll-x`，样式表据此反向平移两者，按钮始终贴在代码块右上角的边框内侧；单行代码块的按钮此前被下边框裁掉一截，现随按钮尺寸（2.5rem → 2rem）收进边框内。
- 站点图标：`theme.toml` 的默认 `favicon` 从 `favicon.ico` 改为随主题分发的 `logo.svg`。主题本身不附带 `.ico`，未显式配置图标的站点此前每个页面都会请求缺失的 `/favicon.ico` 并在控制台报 404；桌面与移动全站 257 页控制台审计现在均为 0 条消息。部署方仍可用 `extra.favicon` 指向自己的图标。
- Rust `gitbook2zola build` 新增 HTML 清洗：默认 `--html strict` 用 ammonia 清洗正文原始 HTML（脚本、事件属性与未列入白名单的标签/属性被移除），fenced/indented 代码、行内代码、Markdown autolink 与普通 Markdown 文本不受影响；`--html allow` 原样放行。真实 FreeBSD 书稿 strict 模式仅 1 个 `<picture>` 的 `<source>` 被剥离、表格中的 `&` 被规范为 `&amp;`，其余 255 个内容文件不变；需要逐字节 parity 时用 `--html allow`。
- 首屏性能：删除 `static/js/theme.js` 初始化时的 `setScrollState()` 调用。导航栏由模板渲染 `top` 类，该函数在首屏读取 `window.scrollY` 会强制整页样式与布局同步完成（实测 130ms）；滚动监听在滚动与回滚时仍正确切换 `top`。同步删除 `sass/_sidebar.scss` 中没有标记引用的 `.VPBackdropClose` 死样式。
- 新增《运行时性能分析（2026-12-10）》：对主题站（本地同构构建）与实际部署（`doc.bsdcn.org`）做冷加载、搜索与滚动采样，给出核心指标、网络负载、主线程热点与优化建议，并附 5 张可交互 SVG 火焰图（`docs/performance/`）。
- Rust `gitbook2zola build --book <slug>` 现在按契约做完整多书前缀：页面与 section 落到 `content/<slug>/`，资源落到 `static/<slug>/`，页面 `nav_key`、TOC 的 `path`/`key`/`keys`、`prev`/`next` 与正文 `@/` 链接统一带 `slug/`，侧栏写到 `toc.doc.<slug>.json` 且不再生成站点级 `toc.json`；单书输出保持不变。
- 修复移动端搜索无法返回：≤560px 时对话框铺满视口，遮罩被完全覆盖，此前只能点顶部返回箭头或按 Esc。现在点击输入框、按钮与结果项以外的任意空白处都会关闭对话框，拖动滚动结果列表不会误触；同时把遮罩关闭判定改为 `pointerdown` 配合同目标点击，触屏上更可靠。关闭时恢复打开前的 `body` overflow，不再覆盖移动端抽屉的滚动锁。
- 恢复标题与首段的间距：`sass/_custom.scss` 的 `p:first-of-type { margin-top: 0 }` 会命中紧跟 H1 的那一段，导致首页标题与正文贴在一起（间距 0）。改为只压掉“正文以段落开头”的段前距，H1 后首段恢复 1.25rem（实测 20px）。
- 移动端“在 GitHub 上编辑此页”改为整行描边按钮：窄屏下最小触控高度 44px、圆角 8px，与上下翻页卡片同一套控件样式；≥640px 保持 VitePress 的 14px 行内文字链接不变。
- 模板转义补强：`base.html` 的 `feed_url` 不再经 `| safe` 输出。带引号的值此前可以闭合 `<link rel="alternate">` 的 `href` 属性并注入标记；危险 scheme 的探测保持不变，并新增“引号不能逃出 link 标签”的回归。
- 侧栏数据文件路径加固：按章节读取的 `toc.doc.<volume>.<chapter>` key 与页面级 `sidebar_toc` 覆盖都会拼进 `load_data` 路径，而 `load_data` 会解析 `..`。含路径分隔符（`/`、`\`）或 Windows 盘符/数据流冒号的值现在被忽略，越界读取站点根目录之外的文件不再可能；中文等 Unicode 目录名不受影响。新增“越界不读取”与“CJK 章节仍生效”两条回归。
- 转换器输出保护：单书与多文档脚本都拒绝把 `--output` 指向主题源码子目录（`bin/`、`templates/`、`sass/` 等）。此前 `--force`/删除重建会清空这些目录。新增两条回归。
- SUMMARY 嵌套上限：Rust 与 TS 导入器最多保留 64 层列表嵌套，更深的条目被丢弃并告警（Rust `GB008`）。解析后的树在解析、校验、序列化与模板阶段都是递归的，1 万层嵌套的 SUMMARY 此前能让 Rust 导入器栈溢出中止。Rust 侧新增单元测试。
- 产物审计与书稿后处理加固：`bin/audit-build.ts` 不再跟随内部链接里的 `..` 越出 `public/` 去检查宿主机文件，畸形 `base_url` 与外链 URL 输出错误而不是抛异常；`normalizeAnchors` 对畸形百分号转义保持原文，不再中断整个转换。各新增一条回归。
- Pages 工作流：安装站点图标前先删除书稿中的同名条目，避免 `cp` 顺着书稿提交的符号链接写入运行器上的其他文件；`pages: write` 与 `id-token: write` 只授予部署作业，构建作业仍为 `contents: read`。
- 多文档构建与部署解耦：`bin/build-multidoc-demo.ts` 新增 `--site-config`（TOML），站点标题、描述、导航、社交链接、站点图标、统计与带 `{{docs}}` 占位符的首页正文全部由部署方提供；主题仓库不再写死 FreeBSD 站点值，未提供时只生成通用占位内容。`presets/freebsd.json` 移除 `analytics_google`/`analytics_google_loader`，单书演示站不再携带统计代码；聚合站的 `theme.toml` 成为统计配置的唯一来源。
- 修复内联脚本被注释提前闭合：`partials/scripts.html` 的 MathJax 与 gtag 注释里写了 `</script>` 字面量，浏览器在注释处就结束 `<script>`，页尾因此渲染出 “cannot terminate this inline script.” 与 `gtag('config', …)` 文本。注释改为不含闭合标签的措辞，并新增两条回归检查（渲染结果里 `gtag('config'` 必须位于 script 元素内；模板行注释不得出现 `</script>`）。
- 修复搜索大结果集无结果：Pagefind 对 “FreeBSD” 这类高频词会返回上千页结果，原实现为每一页都调用 `data()`（逐页取 fragment），任一请求失败即让整批 `Promise.all` 拒绝，搜索框只剩空状态。现在只取前 50 页并用 `Promise.allSettled` 忽略单页失败，既降低请求量又避免整批失败；新增 `RESULT_PAGE_LIMIT` 常量。
- 修复深色模式下 logo 消失：`partials/nav.html` 只配一个 `logo` 时也输出 `light` 类，而 CSS 会在 `html.dark` 下隐藏 `.VPImage.light`，导航栏只剩标题文字。现在只有一个 logo 时输出不带主题类的图片，明暗两套主题共用；同时配 `logo`/`logo_dark` 时才按主题切换，并新增单 logo 回归测试。
- 聚合站首页补充 FreeBSD 中文社区简介与联系方式（社区网站、文档站、GitHub、微信公众号、QQ 群、微信群、Discord、Telegram），文案整合自《FreeBSD 从入门到跑路》首页与 bsdcn.org；站点描述改为“FreeBSD 中文社区维护的中文文档”。
- 聚合站补 `/feed.rss` 别名：Zola 只生成 `feed.xml`，而导航与 `<link rel="alternate">` 指向历史的 `/feed.rss`，Vercel 构建时复制一份同名文档。
- 新增 Rust `gitbook2zola build` 的链接、资产与标题锚点支持（P2b2a）：按参考转换器规则为标题自动编号并写显式 `{#id}`（中文标题原样保留，重名追加 `-1`/`-2`，围栏代码跳过），把相对 `.md` 链接改写为 `@/…`、`README.md`/`index.md` 映射为 `_index.md`，根相对路径先按书稿根再按 `public/` 解析；`.gitbook/assets` 默认只复制正文引用（`--assets referenced`，v1 默认），`--assets all` 可全量复制；`public/` 整树复制到 `static/`，正文引用的其他附件与根 `logo.svg`/`favicon.ico` 按需复制，URL 按页面深度补 `../` 并逐段编码；未列入 SUMMARY 的 Markdown 也生成页面（标题取首个 H1、weight 排在 SUMMARY 页面之后、`nav_key` 用逻辑路径、不进入 toc），并补齐 `render = false` 的 section；危险 scheme（GB002）、越界路径（GB001）、大小写冲突（GB007）、缺失链接/资源（GB006）与未导入的许可文件（GB008）都产生诊断。真实 FreeBSD 书稿生成 257 个内容文件（253 页 + 1 个根索引 + 3 个未列页）与 47 个 section，stock Zola 构建 256 页/47 section 成功，`#基本认证` 锚点与 843 个本地引用全部可解析；referenced 模式实测 838 个唯一图片 URL 全部命中，`static/` 仍约 233 MB（几乎所有资产都被引用）；生成的 `build.sh` 会进入站点目录、复制 `feed.rss` 别名并调用 Pagefind，同时写出 `pagefind.yml`；跨页/同页锚点缺失现在按 `GB003` 报告（真实书稿 0 条）。HTML 清洗、LANGS 与多书前缀留待后续。
- 新增 Rust `gitbook2zola build`（P2b1）：复用 `nav` 的 SUMMARY 解析、诊断码/退出码与输出重叠保护，把书稿物化为 stock Zola 最小站点——`content/` 页面与 section index、TOML front matter（`template`、`weight`、`[extra] nav_key`、`edit_path`、按 SUMMARY 行号与目录索引交错的 `prev`/`next`）、无 README 目录的 `render = false` `_index.md`、根 `toc.json`、最小 `zola.toml` 与只调用 `zola build` 的 `build.sh`。非空输出必须 `--force`，且只清理本命令生成的条目，不删 `themes/`。真实 FreeBSD 书稿生成 253 页、1 个根 section index 与 47 个章节 `_index.md`，fixture 站点通过 stock Zola 构建；链接/资产改写、锚点、HTML 清洗、LANGS、多书前缀与 Pagefind 留待 P2b2（对生成站点运行 `zola build` 的首个错误为跨页锚点 `#基本认证` 不存在）。
- 新增 Rust 导入器骨架 `tools/`：`zola-toc` v1 类型与校验、`gitbook2zola-core` SUMMARY 解析/路径解析/GB001–GB009 诊断、`gitbook2zola nav` CLI（TOC v1 输出、`--check`、`--format json`、源目录只读与输出重叠保护）。真实 FreeBSD 书稿验证 253 页、47 个章节组、1 个 section index；CI 增加 fmt/clippy/test job。
- 导航解析合并为单一入口：`partials/document.html` 一次解析侧栏数据（`toc.doc.<book>.<lang>.json` → `toc.doc.<book>.json` → `toc.<lang>.json` → `toc.json` → 同语言 section 树，跳过 `groups` 为空的数据文件），`partials/sidebar.html` 不再重复 `load_data`，避免侧栏内容与 `has-sidebar` 布局类不一致。侧栏 active/has-active 同时接受 v1 的 `.md` key 与 1.x 的裸 key，并对 `_index.<lang>.md`、`page.<lang>.md` 与自动 section 树做语言归一化；站内 `path` 改走 `nav.href`，当前语言缺译文时回退默认语言，所有语言都没有时隐藏条目。空字符串 `site_title` 回退到 `config.title`。多文档合并阶段同步给页面 `[extra] nav_key` 加 `slug/` 前缀，双书站点的 active 高亮恢复。
- 冻结 GitBook 导入 v1 契约：新增 `schema/toc.schema.json`、`schema/site.schema.json` 与 `docs/contracts/gitbook.md`、`docs/contracts/no-node.md`，明确 stock Zola 构建期导入、侧栏文件选择顺序、路径与 scheme 安全边界、诊断码及去 Bun/Node 的迁移门；现有 TS 转换器与 v1 的主要差异在契约中标注，Rust 导入器列入 P1。
- 安全审计第二轮：转换器不再跟随正文引用的符号链接/目录联接资源。`ensureAsset`/`ensureStaticFile`/`ensurePublic` 用 `realpath` 校验真实路径必须位于书稿（或 `public/`）内，`.gitbook/assets/` 与 `public/` 根目录也会先校验；否则恶意书稿可把宿主机文件复制进 `static/` 并随站点发布。多文档脚本的 `walkFiles` 同样跳过符号链接，避免改写外部文件。
- 模板上下文转义补强：`analytics_google` 与 MathJax 字体路径经 `json_encode` 后把 `<` 转成 `\u003c`，配置值含 `</script>` 时不能再闭合内联脚本；`feed_url`、侧栏 `toc.json` 的 `href`、404 返回链接与编辑链接统一做危险协议检查（含空白/控制字符绕过），侧栏外链复用 `nav.href`。
- 搜索结果摘要不再把解析后的 DOM 序列化回 `innerHTML`，而是逐节点输出转义文本与无属性 `<mark>`，消除自定义清洗器的 mutation-XSS 理论面。
- 构建链加固：字体、图标、vendor CSS 生成脚本不再信任 `.cache` 的 `.complete` 标记，每次校验 tarball 并重新解压；CI 的 Bun 固定到 1.4.5；Pages 手动触发可用 `book_ref` / `site_assets_ref` 复现书稿与站点资源版本。
- 本地脚本完整性补齐：MathJax 入口 `tex-svg.js` 也输出 SRI 与 `crossorigin`；`integrity` 配置同时把布尔 `false` 与字符串 `"false"` 识别为关闭；产物审计的危险协议检测先归一化空白/控制字符，不再漏报 `java\tscript:`。
- 回归测试补充：符号链接目录/文件资源与 `public/` 根链接不得进入 `static/`、`toc.json` 危险协议不渲染、`feed_url` 危险协议被丢弃、GA id 不能闭合内联脚本、404 的 `java\tscript:` 返回链接被丢弃。
- 顶栏的外观开关与社交链接（含 RSS 入口）改为常驻：桌面端空间不足时只折叠菜单项与语言切换，夜间模式和 RSS 不再被收进 `⋯` 菜单；移动端保持原有布局。
- 使用者侧不再依赖 bun：转换器与多文档构建改为生成 POSIX `build.sh`（`zola build` → `feed.rss` 别名 → `pagefind`），不再生成 `package.json` 与 `build.ts`；文档改用 Pagefind 独立二进制，主题使用者只需要 Zola 与可选的 Pagefind。仓库自身的字体、图标、测试与审计脚本仍用 bun，仅作开发工具链。
- 多文档构建把预设中的 `analytics_google` 与 `analytics_google_loader` 写入聚合站配置，单书与多文档部署共用同一套 Google Analytics 设置，不再只在单书生成结果里出现。
- 安全审计：转换器所有读写路径经过目录包含校验，拒绝 `../` 逃逸；SUMMARY、正文链接、404 返回链接、编辑链接与导航统一过滤 `javascript:`、`data:`、`vbscript:`、`file:` 等危险协议。
- 搜索结果片段改为白名单清理（仅保留 `<mark>` 并去除属性），结果 URL 限制为同源，避免异常索引通过 `innerHTML` 注入。
- 本地 CSS/JS 默认输出 SRI（sha384）与 `crossorigin`，新增 `extra.integrity` 开关；CI 的 Actions 固定到提交 SHA、使用只读 token 并关闭 checkout 凭据持久化。
- 外链统一 `rel="noopener noreferrer"`；多文档构建脚本补输出目录保护与 TOML 转义。
- 移动端专项比对（320/390/667 横屏/768，明暗两套）：修复导航根相对链接被吞掉、搜索结果标题被首次 `scrollIntoView` 顶出视口、320px 下 CJK 字体导致标题截断；搜索框可见左缘与 H1 对齐。
- 新增 section 树侧栏回退：没有 `toc.json`/`toc.<lang>.json` 时，从 `content/_index.md` 的 `subsections`/`pages` 自动生成侧栏，按 `weight` 排序并标出当前页；`toc.json` 仍优先。
- 新增三级设置覆盖 `page.extra → 最近父 section.extra → config.extra`，接入 `math`、`lightbox`、`copy_code`、`outline_level`；修复 section 关闭 MathJax 后子页面仍加载的问题。
- 新增 `templates/components/seo.html`：Open Graph/Twitter 卡片、`article:published_time`/`article:modified_time`、真实译文的 `hreflang`/`x-default`、404 `noindex`；语言切换器只在真实译文上输出 `hreflang`/`rel=alternate`，回退首页不再冒充译文。
- 新增可选 `image` 组件：同目录资源优先、`get_image_metadata` 补 `width`/`height`、`loading="lazy"`/`decoding="async"`、图注与 `zoom=false`。
- `theme.toml` 预置 `[extra.i18n.en]` 与 `[extra.i18n.zh-CN]` 两份界面文案；新增 `bin/check-ui-strings.ts` 校验 `theme.toml`、`zola.toml`、转换器与 `i18n.html` 的键集一致，CI 已接入。
- 新增 `og_image`、`og_locale`、`copy_code` 配置，并写入演示站与转换器生成的配置。
- 源码与注释移除上游品牌字样：样式同步脚本改为 `bin/sync-vendor-css.ts`，厂商样式与字体表的生成注释中性化，`@layer` 改为 `__theme_base`；主题运行时的外观偏好键改为 `zola-theme-appearance`（旧键下的偏好不会迁移，首次访问回到跟随系统）。
- 代码块复制按钮、侧栏折叠按钮、侧栏导航与翻页器的无障碍文案接入 `extra.i18n`（新增 `copy_code_label`、`copied_label`、`toggle_section_label`、`sidebar_nav_label`、`pager_label`），不再写死英文。
- `pagefind` 默认改为关闭：没有索引时不再渲染点不动的搜索框与模态；演示站、转换器与 Pages 构建仍显式开启。
- 主题脚本补上空节点防护；`.no-transition` 的初始状态改用双 `requestAnimationFrame` 解除；搜索关闭后把焦点还给打开它的按钮；反转过渡时清理残留的 enter/leave 类，移动端导航不再卡在过渡状态。
- 图片缩放不再接管链接图片；正文图片加 `data-no-zoom` 可单独退出。
- 新增 `custom_css`：站点可在 `static/` 放自己的样式表，由主题在 `main.css` 之后加载，无需改主题 Sass。
- `.gitignore` 精简为本项目实际产物；`theme.toml` 补 `tags` 与演示站地址。
- 撤下 Giscus 评论插件：删除评论模板、明暗同步脚本、配置项与预设字段，主题不再加载任何第三方评论。
- 主题的全部可调项写入演示站 `zola.toml` 与转换器生成的配置（品牌、导航、布局、界面文案、页脚、404、功能开关、统计），不再依赖隐藏的 `theme.toml` 默认值。
- 首页标题不再重复站点名（按 VitePress `createTitle` 规则：标题与站点名相同时不加后缀）。
- “最后更新于”按 VitePress 规则处理冒号间距与浏览器语言格式化；大纲下拉按钮消除模板空白节点带来的 3.2px 宽度偏差。
- 图片恢复为 eager 加载（VitePress 2.0.0-alpha.21 的 `markdown.image.lazyLoading` 尚未生效）。
- 转换器修正预设 `i18n` 表可能把后续 `[extra]` 键并入子表的问题；`[extra.i18n.<lang>]` 统一写到配置末尾。
- 数学公式升级到 MathJax 4.1.3（New Computer Modern 字体）。TeX 扩展与 SVG 字体动态范围随主题分发，`loader.paths.fonts` 指向本地副本，渲染不访问 CDN；语音与 Braille worker 不启用，与 VitePress 站保持一致。
- 新增 GitHub Pages 工作流：检出 FreeBSD-Ask 书稿、用转换器生成演示站并发布，用于和 docs.bsdcn.org 逐项比对。
- 修正导航溢出计算：把搜索框的 4rem 外边距计入固定占用，空间不足时菜单不再压到搜索框上。
- 修正 48rem 以下导航栏仍显示社交图标的问题：`.VPSocialLinks` 与 `.VPNavBarSocialLinks` 权重相同，调整声明顺序让导航栏的隐藏规则生效。
- 修正社交链接里 `get_url` 结果被斜杠替换逻辑破坏的问题（`https://` 被压成 `https:/`）。
- 修正 RSS 自动发现的 MIME 类型：`feed.xml`/`rss.xml` 按 RSS 2.0 输出，`atom.xml` 才是 Atom；`feed_url` 只用于默认语言，其他语言指向各自的 `/<lang>/feed.xml`。转换器为每种语言写入 `generate_feeds` 与 `feed_filenames`。
- MathJax 改为只为正文里的真实公式分隔符加载：先剔除渲染后的 `<pre>`/`<code>` 再检测，整本书 256 页里只有 2 个公式页下载 MathJax，含 shell 提示符 `$` 的 130 余页不再误加载；页面可用 `[extra] math` 覆盖。
- CSS、字体表、主题脚本与搜索脚本改用 `get_url(cachebust=true)` 附加内容哈希，部署后自动失效旧缓存。
- 语言切换器不再因当前语言缺少 `language_names` 而整体消失（当前语言的显示名仍以 `extra.language_names` 为准，缺失时显示语言代码）；其他语言可直接使用 `[languages.<code>.translations] language_name`，缺少首页的语言会被省略而不是构建失败。多语言导航里的 `@/` 链接在当前语言缺译文时回退默认语言，任何语言都不存在时隐藏。
- Pagefind 脚本地址改由 `get_url` 生成，避免 `base_url` 尾部斜杠产生双斜杠；查询分词改用页面自身语言，不再写死中文。
- 自定义 RSS 模板支持 section/taxonomy feed 的标题与链接，并容忍语言级 `description` 为空；演示站页面补上日期，RSS 不再为空。
- 修正 `nav.href` 不处理根相对链接的问题：`link = "/feed.rss"` 这类写法会被解析成空串，社交链接模板据此整条丢弃，导航栏因此一直没有 RSS 入口；现在回退到 `get_url`。
- 导航栏搜索框左缘改为与 H1 左缘（正文列左缘）重合，不再跟随段落 2em 首行缩进右移；导航溢出预算按计算后的外边距计入，无需改动脚本常量。
- 新增多文档构建脚本 `bin/build-multidoc-demo.ts`（支持 `--config` 文档清单）：可把多个 GitBook 仓库转换、合并成一个 Zola 站点，顶部导航、全站 Pagefind 搜索与逐文档侧栏同时生效；主题仓库的 Pages 仍只部署《FreeBSD 从入门到跑路》单书测试，正式聚合由 `FreeBSD-Ask.github.io` 构建并部署到 Vercel。
- 主题侧栏新增 `toc.doc.<doc_key>.json` 约定：按页面顶层目录选择侧栏，缺失时回退 `toc.<lang>.json`/`toc.json`；单文档站点行为不变。
- 多文档构建补齐 GitBook 旧锚点映射（`id-23.3.16.-…`、去点编号与少量拼音别名）与空链接清洗，三书聚合的 `zola check --skip-external-links` 通过。
- 安全加固：转换器拒绝符号链接、语言目录/输出路径逃逸与 `javascript:`/`vbscript:`/`file:` 链接；转换器与多文档脚本都拒绝会删除工作目录、主题或书稿源目录的输出路径；`--config` 的 `slug`/`dir` 限安全相对路径。
- 构建脚本在解压前校验固定 npm tarball 的 sha512；Pagefind 固定到 1.6.0，转换器生成的 demo 也写精确版本。
- 模板重构：大纲只渲染一次并同时按 `min`/`max` 判断，修复“页面只有范围外标题时渲染空大纲”；非循环场景的 `set_global` 改为 `set`；Sidebar 自动树用捕获值判断 active。
- 安全加固：搜索摘要只保留无属性 `<mark>`，搜索跳转限制同源；大纲滚动高亮不再把 hash 拼进 CSS 选择器；MathJax 字体路径与 GA 配置改用 `json_encode`/`urlencode`。
- 新增 `extra.integrity`（默认 `true`）：本地 CSS/JS 输出 sha384 SRI；CDN 或代理会改写资源时可在站点配置中关闭。
- 导航条目支持 `items` 下拉分组、`activeMatch` 正则、每项 `target`/`rel`/`noIcon`；桌面端为浮层，移动端为手风琴，溢出时整组进入 `⋯` 菜单。
- `outline_level = false` 关闭大纲；`toc.json` 的 `group.collapsed`/`item.collapsed` 支持初始折叠，当前页所在分组自动展开。
- 新增站点页脚 `[extra.footer]`（仅无侧栏页面渲染）、`show_site_title`、`logo_dark`、`logo_alt`、`logo_link`；`site_title`/`logo` 保持字符串类型，避免 Zola 配置合并的类型冲突。
- 新增首页布局：根 section 的 `[extra] layout = "home"` 或 `[extra.hero]` 启用 hero 与 features；`Badge` 组件支持 tip/info/warning/danger。
- “最后更新于”支持 `last_updated_date_style`/`last_updated_time_style`/`last_updated_locale`（Intl dateStyle/timeStyle）。
- 转换器按完整结构写回 `nav`/`social_links`（分组、`texts`、`activeMatch`、`target`、`rel`、`noIcon`），不再只保留 `text`/`link`。
- 新增 `bin/test-theme.ts` 与 CI 步骤：fixture 覆盖导航分组、activeMatch、`outline=false`、侧栏折叠、页脚、首页、Badge、SRI 与转换器路径/协议防护。
- 新增 `bin/audit-build.ts`（`bun run audit`）并在 CI 构建后执行：审计 `public/` 的资源外联、缺失文件、危险协议、图片 alt、SRI、标题层级、重复 id、内部链接与跨页锚点，并按目录项逐段比对大小写，提前发现 Linux 部署才暴露的 404。脚本与样式必须自包含，Google Analytics 按配置放行；正文里的站外图片与视频属作者内容，只提示不阻断。Pages 工作流在发布前对真实书稿执行同一审计。
- 演示站 `base_url` 与 `feed_url` 从遗留的 `http://localhost:1111` 改为 `https://docs.bsdcn.org/zola-vitepress-theme/`；Pages 构建仍按工作流派生的真实地址覆盖。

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
