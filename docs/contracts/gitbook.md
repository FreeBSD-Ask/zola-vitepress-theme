# GitBook 导入契约 v1

本文件冻结 GitBook/HonKit 书稿导入 Zola 的数据契约与行为边界，供实现与测试逐条对照。契约不依赖实现语言。

参考实现是 Rust CLI：[`tools/crates/gitbook2zola`](../../tools/crates/gitbook2zola)（单书 `build`/`nav`）与 [`gitbook2zola-core::multidoc`](../../tools/crates/gitbook2zola-core/src/multidoc)（多书模式 `build --config`）。1.x 的 TypeScript 实现已于 2026-12-13 删除，删除前的产物逐字节基线固化在 [`tests/parity/manifest.sha256`](../../tests/parity/manifest.sha256)（历史存档，不再作为当前实现的等价性断言；见 [no-node.md](no-node.md)）。下文“参考实现”一律指这套 Rust 实现。

数据形状由两份 JSON Schema 定义：

- [`schema/toc.schema.json`](../../schema/toc.schema.json)：侧栏数据（`toc.json`、`toc.<lang>.json`、`toc.doc.<slug>.json`）。
- [`schema/preset.schema.json`](../../schema/preset.schema.json)：单书 `--preset <file>` 的 JSON 契约（顶层 `title`/`description`/`default_language` 须为字符串，其余键透传 `[extra]`）；`preset::from_json` 对这三个键做类型校验。
- [`schema/site.schema.json`](../../schema/site.schema.json)：**历史契约**——1.x TypeScript 导入器使用的归一化站点配置（品牌、许可、预览图、编辑链接、顶层导航），当前 Rust 实现不读取；多书站点配置改用 `site.toml`（顶层站点身份与构建输入 + `[extra]` 主题覆盖 + 可选 `[zola]` 白名单表）。

## 目的与范围

目标是把 GitBook 用 `SUMMARY.md` 描述目录、用平铺 Markdown 描述正文的仓库，在**构建期**导入成 **stock Zola**（官方发布版，未打补丁）站点：

- **不改 Zola 核心，不 fork**。导入器只生成标准输入：`content/*.md`（含 TOML front matter）、`toc.*.json`、`zola.toml`、`static/` 资源与一个 POSIX `build.sh`。Zola 版本以主题的 `min_version`（0.23.6）为下限。
- **不新增 Zola 扩展点**。不用 shortcode 模拟 GitBook 语法，不在模板里解析 SUMMARY，不在浏览器里改写 DOM。
- **导入器只读书稿**。构建产物写在独立输出目录，不得回写源仓库；`--check`/`parity` 模式只比较、不写盘。

范围之外：GitBook 的在线编辑体验、GitBook 插件、客户端路由、运行时脚本转换，以及下文“明确不做”列出的语法。

## 实现状态

本文件描述的导入契约（SUMMARY 解析、内容映射、链接与资产、锚点、HTML 清洗、诊断与退出码）已**全部满足**。例外是 `schema/site.schema.json`：它是 1.x TS 时代的“归一化站点描述”v1 形状，当前 Rust 实现不读取也不校验该文件；单书使用 `--preset` JSON（`title`/`description`/`default_language` + 其余键透传 `[extra]`），多书使用 `site.toml`（见 `schema/site.schema.json` 文件头的说明与下文“站点配置输入”）。下表给出与早期文档（TS 时代）容易混淆的对照：

| 条目 | 早期文档的表述 | 当前实现 |
| ---- | -------------- | -------- |
| 诊断码 | “P1 补 `GB003`”“统一 `exit 1`” | `GB001`–`GB009` 全部实现，退出码按 `0/1/2/3` 分层 |
| HTML 清洗 | “参考实现没有接入 HTML 清洗” | 默认 `--html strict`，白名单清洗原始 HTML；`--html allow` 才原样放行 |
| 许可证文件 | “`LICENSE.md` 也会出现在站点里” | `LICENSE`/`COPYING` 默认不导入，见“内容映射” |
| 大小写归一化 | “单书完全没有；多书会写回书稿” | 只读审计（`GB007` 报告），链接在生成产物里归一化，**不写源仓库** |
| `--check` / 确定性 | “转换器还没有 `--check`” | `nav --check` 逐字节比对；`parity manifest/check` 与 `build --parity` 比对参考产物 |
| TOC 形状 | “1.x 裸 key、每个条目写 `children: []`” | 直接输出 TOC v1，`key`/`keys`/`nav_key` 为带 `.md` 的逻辑路径，落盘前经 `TocDocument::validate()` |
| 资源前缀与语言 | “相对资源前缀没有算语言前缀” | 按语言的页面 URL 深度计算，LANGS 资源解析有回归测试 |
| 重复 key | “静默覆盖” | 按 `GB004` 失败 |

## 支持子集

导入器只承诺下表列出的 SUMMARY 语法；表外语法按“明确不做”处理。无法识别的行必须产生诊断，不得静默吞掉整段目录。当前 Rust 解析器（单书与多书共用 `parse::parse`）对未匹配行、`###` 及更深标题、未闭合围栏与超深嵌套均输出带行号的 `GB008` 警告，对分隔线输出 `GB009` 警告；多书构建将这些警告打印到 stderr（warning 级别，不因书稿告警中断整站构建），单书 `nav`/`build` 按诊断级别与退出码规则处理。

| 语法 | 含义 | 契约行为 | 参考实现 |
| ---- | ---- | -------- | -------- |
| `# Title` | 全书标题 | 开启一个分组；多个分组时把后续分组嵌套进首个带标题的分组，形成“一层标题 + 多层章节”结构 | 支持（`group.root = true`） |
| `## Part` | 分节 | 开启一个分组，嵌套在标题分组内 | 支持 |
| `###` 及更深 | 书稿的三级分节 | 契约只把 `#` 与 `##` 定义为分组；`###` 行识别为“未支持语法”并给出诊断 | 支持（`GB008`） |
| `*` / `-` | 列表项 | 生成条目；两种标记等价 | 支持 |
| 缩进嵌套 | 子条目 | 缩进更深的条目成为上一层的 `children`；制表符按 2 个空格计 | 支持 |
| `---`、`***`、`___` | 分隔线 | 容忍出现；v1 不表达分隔线，导入器丢弃并给出一条低级别诊断 | 支持（`GB009`） |
| 无链接分组项 | `* 分组名` | 生成无 `path`/`href` 的纯标题条目，必须带子项；没有子项时诊断并丢弃 | 支持（`GB008`，整组无有效条目时告警丢弃） |
| 外链 | `* [文字](https://…)` | 生成 `item.href`；只允许 `http`、`https`、`mailto`、`tel`；不安全 scheme 告警并丢弃 | 支持（归一小写 scheme；`//` 与其他 scheme 拒绝：单书 `GB002` 丢弃，多书告警并省略 `href`）；`href` 不带 `children` |
| 锚点 | `* [文字](page.md#anchor)` | 条目只表达页面，锚点不进入 `toc`；SUMMARY 锚点可用性在构建期检查并报告 | 支持（`GB003`，可映射的按编号规则重映射） |
| `README.md`、`index.md` | 目录首页 | 映射为 `_index.md`（Zola section） | 支持 |
| `LANGS.md` | 多语言清单 | 每个语言目录各有一份 SUMMARY，分别生成 `toc.<lang>.json` | 支持 |
| 围栏代码块 | 三反引号围住的行 | SUMMARY 中出现时整块跳过，防止示例语法进入侧栏 | 支持 |

补充约束：

- 条目的链接必须占满整行（`* [文字](链接)`），不能写成 `* [文字](链接) 补充说明`；后者按“带方括号的纯文本”处理并输出带行号的 `GB008` 警告（若不含子项则按无链接条目规则一并丢弃）。
- 条目文字中的行内 Markdown 会被剥离，只保留纯文本标题；图片、裸 URL 不作为标题内容。
- SUMMARY 中引用不存在的文件（或非 `.md` 目标）必须告警并跳过，不得生成死链：单书解析器输出诊断并丢弃对应条目；多书侧栏构建器对不存在或路径不安全的 `.md` 目标输出 `GB005` 并省略其 `path`/`key`，非 `.md` 且无子项的目标按无链接叶子项规则告警丢弃。

## 内容映射

| 源 | 目标 | 说明 |
| -- | ---- | ---- |
| `SUMMARY.md` | `toc.doc.<book>.json`（v1 形状）或 `toc.json` / `toc.<lang>.json` | 侧栏数据；顺序即 SUMMARY 顺序。同时决定页面 `weight` 与 `[extra] nav_key` |
| `README.md`、`index.md` | `_index.md` | 目录首页映射为 Zola section 索引；根目录的 README 映射为 `content/_index.md`（`template = "index.html"`） |
| 没有 README 的章节目录 | `_index.md`（`render = false`、`[extra] no_page = true`） | 只为维持 section 层级，不产生路由；面包屑据此显示为纯文本而不是 404 链接；标题取分组标题，weight 取分组顺序 |
| 其余 `.md` | 同名 `content/**/*.md` | 未列入 SUMMARY 的页面同样渲染，标题取首个 H1 |
| 许可文件（`LICENSE`、`COPYING.*`） | 不导入 | 默认不当作内容页；可作为站点元数据来源，页脚版权由站点配置显式给出。需要导入时用与 `include_license_files` 等价的开关，默认关闭 |
| 页面 front matter | `title`、`template`、`sort_by`、`weight`、`date`、`updated`、`[extra] nav_key`、`edit_path`、`updated`、`prev`、`next` | `date`/`updated` 来自 Git 提交时间；顶层 `updated` 供 Zola sitemap/Atom 使用，`[extra] updated` 供页脚/JSON-LD；`weight` 来自 SUMMARY 顺序（section 取分组序号） |
| 相对 `.md` 链接 | `@/book/path.md#anchor` | 只在目标文件存在时改写；`README.md`/`index.md` 目标改写为 `_index.md`；锚点原样保留 |
| `.gitbook/assets/**` | `static/assets/**` | 页面里的引用改写为相对 URL（按页面深度补 `../`），文件名做 URL 编码 |
| 书稿内其他附件 | `static/<原相对路径>` | 只复制被引用的文件；`--assets=all` 时整棵 `.gitbook/assets` 树全量复制 |
| 根相对链接 `/x` | 按书稿根解析 | 先按书稿根解析，仍不存在时再按 `public/x` 解析；两者都不存在时保留原样并诊断 |
| `public/**` | `static/**` | 整树复制；供根相对链接兜底 |
| 书稿根的 `logo.svg`、`favicon.ico` | `static/logo.svg`、`static/favicon.ico` | 书稿资源；多书与单书都**不会**自动把它提升为站点图标，站点图标由预设 `logo`/`favicon` 或 `--site-assets` 显式指定 |
| 危险 scheme | 丢弃 | `javascript:`、`vbscript:`、`file:` 及非图片 `data:` 的链接替换为 `#`（图片保留原样并告警） |
| 原始 HTML | 按清洗策略输出 | 见“HTML 清洗” |
| 旧锚点 | 重映射到显式标题 ID | 见“锚点策略” |

- **含点文件名 slug（URL 稳定性）**：`slugify.paths = "safe"` 保留文件名中的点号，但末段形如 `…jbofreebsd.org` 或 `…13.2` 的 URL 在开启 `trailingSlash` 的托管平台（如 Vercel）会被当作带扩展名的文件而 308 去掉尾斜杠，浏览器随之把页面级相对图片路径解析到错误层级导致图片 404。因此转换器对文件名 stem 含 `.` 的非 section 页面显式写出顶层 `slug`（把 `.` 换成 `-`，保留中文），并对同目录/同语言命名空间内的 slug 冲突追加 `-2`、`-3` 后缀（先为天然无点 slug 占位，避免与已有 `foo-org.md` 撞车）；非点号文件名与 `_index.md` 不写 `slug`，URL 完全不变。历史遗留外部地址的重定向由部署方的服务器端重定向（如 `vercel.json` `redirects`）负责，不依赖 Zola 基于 meta refresh 的 `aliases` 目录页去对抗宿主去斜杠规则。

## 侧栏文件选择顺序

主题按以下顺序读取侧栏数据。主题跳过不存在或 `groups` 为空的候选文件；写入方仍必须保证条目全部可解析，`doc_key`/`book` 一致性由导入器/校验器负责（主题不感知文件名）：

1. `toc.doc.<book>.<lang>.json`：多书 + 多语言同时存在时使用，按书与语言双重隔离。
2. `toc.doc.<book>.json`：多书单语言，或该书所有语言共用的侧栏。
3. `toc.<lang>.json`：单书多语言，或全局语言侧栏。
4. `toc.json`：单书默认语言或全局回退。
5. 同语言 section 树：没有任何侧栏数据时的自动回退。

`doc_key` 取当前页面 `doc.relative_path` 的首段并去掉 `.md` 与语言后缀，必须匹配 `^[A-Za-z0-9_][A-Za-z0-9_-]*$`（根页面得到 `_index`）；`book` 字段必须与该段逐字符一致，不允许路径拼接。单书站点不写 `toc.doc.*`，直接使用第 3–5 项。`book` 在 `toc.json` / `toc.<lang>.json` 中可省略，在 `toc.doc.*` 中必须由校验器按文件名校验，JSON Schema 本身不感知文件名。

`components/sidebar.html` 的站内 `path` 走 `nav.href` 的 `get_page`/`get_section(allow_missing=true)` 回退：当前语言缺译文回退默认语言，任何语言都不存在时整条隐藏；`document.html` 的 `has_sidebar` 与 sidebar 共用同一 resolver。多语言缺译文与空 `groups` 回退都有 fixture 回归。

## 链接与资产规则

**只处理 Markdown 链接**。导入器改写以下位置，其余一律不动：

- 行内链接与图片：`[文字](目标)`、`![说明](目标)`、带双引号或单引号标题的 `[文字](目标 "标题")`、尖括号目标 `[文字](<含空格目标>)`；单遍扫描器按方括号/圆括号深度与转义符解析，正确处理 `[![alt](图)](页面)` 这类嵌套（外层链接改写或降级时内层图片目标独立处理，绝不损坏图片地址）。
- 引用式链接定义：`[id]: 目标`。
- 原始 HTML 中的 `src=`、`href=` 属性（同时支持双引号、单引号与无引号写法）；标签边界按引号感知的扫描确定，属性值中含 `>` 不会截断标签。

以下位置**跳过**：

- 围栏代码块（三反引号或三波浪号围住的内容）与缩进代码块（行首 4 个及以上空格）。
- 行内代码：扫描器遇到反引号时按 CommonMark 匹配相同长度的反引号结束串并整段原样跳过（支持双反引号内嵌单反引号），不使用占位符替换与还原，因此 `` `[x](y)` `` 与代码跨度内的 HTML 标签都不会被误改。
- 已经是 http(s) 外链的目标、`//` 协议相对地址、`@/` 内部链接、纯锚点 `#…` 与 `mailto:`；其他 scheme（含危险 scheme）交给 `TargetRewriter` 按安全白名单处理或替换为 `#`。
- 行内代码之外的 HTML 片段不解析 DOM，仅在扫描出的完整标签内按属性正则处理 `src`/`href`。

**路径归一化**：

- 目标先做 URL 解码、拆分锚点，再按 POSIX 规则与当前页面目录拼接，`..` 逐段消解。正文改写 v1 只处理锚点；带 `?query` 的页面链接按“原样保留并诊断”处理，避免把查询串当文件名去判定存在性。
- 根相对目标（`/x`）按书稿根解析；解析后仍不存在时，再按 `public/x` 解析。
- 所有读写路径必须落在允许根内：源文件必须在书稿根内，输出必须在 `content/` 或 `static/` 内；越界一律拒绝并报 `GB001`，不得“归一化到安全位置”后继续。
- **Windows 大小写**：书稿里的链接大小写可能与磁盘文件名不一致（Windows 不区分，Linux 部署直接 404）。导入器必须按磁盘真实文件名归一化大小写；大小写冲突（同一目录下存在仅大小写不同的两个文件）按 `GB007` 报告。归一化只作用于生成产物里的链接文本，**不写回书稿**；`normalize_source_case` 是只读审计。
- **符号链接**：遍历与复制不得跟随到书稿之外；目标经 `realpath` 后仍须位于书稿（或 `public/`）之内，否则拒绝并报 `GB001`。整树复制（`copyTreeSafe`）完全跳过符号链接与目录联接；单文件复制可以跟随书稿内部的链接，但必须先做真实路径校验。恶意书稿不能借符号链接把宿主机文件复制进站点。

**资产模式**：

| 模式 | 行为 | 取舍 |
| ---- | ---- | ---- |
| `referenced`（v1 默认） | 只复制正文实际引用的 `.gitbook/assets` 文件 | 产物最小；误删或动态拼接的资源可能漏拷，需靠诊断兜底。`gitbook2zola build` 默认使用该模式 |
| `all` | 整棵 `.gitbook/assets` 树复制到 `static/assets/` | 行为最稳，但体积不可控：FreeBSD 书稿实测复制 233 MB；需要显式 `--assets all` |

`public/` 与书稿品牌文件始终整树复制；切换模式不改变这部分行为。页面里的相对资源前缀按**当前语言的页面 URL 深度**计算（含 Zola 的非默认语言前缀），因此 `content/page.en.md` 生成的 `../assets/pic.png` 不会解析到 `/en/assets/pic.png`；LANGS 资源解析有回归测试。

## 锚点策略

- **以显式 ID 为准**。生成配置固定 `[slugify] anchors = "on"`、`paths = "safe"`；标题未写显式 ID 时，锚点由 Zola 生成，导入器不得二次猜测。参考站的历史深层链接由上游默认主题规则产生，因此导入器按同一规则计算一遍并写成显式 ID（`{#id}`），让 Zola 原样采用；显式 ID 必须与参考站规则一致，并用固定语料对照 Zola 的实际渲染结果。规则：NFKD 归一化并去掉组合符与控制字符，空白与标点替换为 `-`，连续 `-` 折叠，首尾 `-` 去掉，首字符为数字时加 `_` 前缀，最后转小写；重名时追加 `-1`、`-2`。
- **旧锚点兼容语料**（跨页链接 `other.md#旧锚点`）：
  - `#id-23.3.16.-kuo-zhan-chi`：`id-` 前缀 + 编号 + 拼音，按编号匹配目标页标题；
  - `#a.2.6.-…`：字母编号；
  - `#35511-…`：把编号中的点省掉的紧凑形式；
  - `#4-故障排除`：生成 ID 去掉前导下划线的形式。
- **例外登记**：没有编号可对照的旧锚点只能显式登记别名表（`gitbook2zola-core` 的 `ANCHOR_ALIASES`，目前只有 `diao-shi-pxe-wen-ti` → `35.10.3` 一条）。别名表随仓库维护，新增条目必须写清来源页面。
- **不得静默跳过缺失锚点**：无法映射的锚点必须计入诊断（`GB003`），并给出页面、行号与目标锚点；跨页链接保留页面链接并去掉锚点，同页链接退化为页顶，这是降级行为而不是成功。构建摘要打印“已修复 / 已降级 / 未匹配”三个计数，样本最多列 10 条。

## HTML 清洗

- **默认严格模式**：导入器默认使用**自定义白名单**清洗正文原始 HTML（`--html strict`，默认值），未列入白名单的标签被剥离（保留文本），未列入白名单的属性被删除。不要把它等同于 `ammonia` 的默认配置：`ammonia` 默认允许 `article`、`aside`、`figure`、`var` 等标签，也允许 `ftp`、`bitcoin` 等 scheme，默认属性集与下面的清单不同。白名单必须由本项目逐项维护并配测试。
- **允许的标签（默认）**：`a`、`abbr`、`b`、`blockquote`、`br`、`code`、`dd`、`del`、`details`、`div`、`dl`、`dt`、`em`、`h1`–`h6`、`hr`、`i`、`img`、`kbd`、`li`、`mark`、`ol`、`p`、`pre`、`s`、`small`、`span`、`strong`、`sub`、`summary`、`sup`、`table`、`tbody`、`td`、`tfoot`、`th`、`thead`、`tr`、`u`、`ul`。
- **允许的属性（默认）**：`title`、`lang`、`dir`、`href`、`src`、`alt`、`width`、`height`、`colspan`、`rowspan`、`start`、`align`（仅表格）。`href`/`src` 的 scheme 白名单与链接规则相同（`http`、`https`、`mailto`、`tel`、站内根相对）。`class`、`id`、`data-*`、`style`、`on*`、`srcset` 默认不放行：`class`/`id`/`data-*` 会与主题的 `VPSidebar`、`data-pagefind-*`、`data-sidebar` 等选择器和脚本交互，不能把不可信书稿的原始属性直接带进页面。
- **放行开关**：只有显式 `--html allow` 才按原样输出原始 HTML。该开关必须写进构建日志与诊断摘要，让部署方知道站点内容不再经过清洗。
- **fail-closed**：配置值非法（未知的 `--html` 取值、无法解析的白名单文件）直接失败，不得回退到“全部放行”。清洗器自身的解析错误同样按失败处理。
- 主题不重复清洗正文：Zola 渲染后的 `page.content` 是可信内容，模板不做二次过滤；因此清洗责任完全在导入器这一层，一旦 `--html allow` 就等于放弃这层保护。**接收不可信书稿时必须保持默认 `strict`**。

## prev/next 与 nav_key

- **翻页按 SUMMARY 顺序**，不是目录顺序（目录顺序受文件名与 `weight` 影响）。多语言站按语言各自分桶，译文页只与同语言的相邻页配对。
- **目录索引也参与翻页**：列在 SUMMARY 里的 `README.md`/`index.md`（映射为 section 索引）与普通页一样进入序列，生成 `prev`/`next`；未列入 SUMMARY、仅为维持层级生成的 `_index.md` 不参与。
- 每页写 `[extra] prev = { title, path }` 与 `[extra] next = { title, path }`，`path` 是 `@/…` 内部路径；主题的页脚模板直接读取这两个字段，锚点与标题不参与。
- **`nav_key`**：页面写 `[extra] nav_key`，值与 toc 条目的 `key` 逐字符相同，模板据此渲染 `aria-current` 与分组展开。根 section 的 `nav_key` 可以省略，模板回退到 `doc.relative_path`：默认语言为 `_index.md`，译文根页的物理相对路径是 `_index.<lang>.md`，主题会归一化为 `_index.md` 后再匹配；如果写入，默认语言写 `_index.md`，不能写 1.x 的 `_index`。`README.md`/`index.md` 映射出的根 section 与 toc 根条目是同一个 `_index.md`，因此根 README 条目可以在首页正确高亮。
  转换器（单书与多书）写出的 `nav_key` 均为带 `.md` 的逻辑路径，与 toc `key` 及 `doc.relative_path` 一致（目录 README 对应 `_index.md` 而非 `README`）。单书自动创建的非根合成 `_index.md` 写 `{dir}/_index.md`，根页省略 `nav_key`（模板回退 `doc.relative_path`）或由 `root_section_front_matter` 写 `_index.md`；多书根页省略 `nav_key`，由模板回退为 `<slug>/_index.md` 并与多书 toc 中的根条目 `key` 逐字符一致。多书构建时侧栏所有条目（含首页 README 项）均渲染并据 `nav_key`/`key` 匹配 `aria-current`。
- 字段对应关系：

| 主题字段 | 来源 | 消费位置 |
| -------- | ---- | -------- |
| `[extra] nav_key` | toc `key`（v1 带 `.md`） | `partials/sidebar.html`、`components/sidebar.html` |
| `[extra] prev` / `[extra] next` | SUMMARY 相邻页 | `partials/doc-footer.html` |
| `[extra] edit_path` | 书稿相对路径 | `partials/doc-footer.html` 拼接 `edit_link_pattern`（单书站点） |
| `[extra] edit_link` | `https://github.com/<repo>/edit/<branch>/<edit_path>` | `partials/doc-footer.html` 优先使用；多书合并阶段按 `docs.json` 的 `repo`/`branch` 写入，避免所有书共用一本书的仓库 |
| `updated`（页面顶层） | Git 提交时间 | Zola sitemap `<lastmod>`、`templates/atom.xml` `<updated>`、`templates/feed.json` `date_modified` |
| `[extra] updated` | Git 提交时间 | `partials/doc-footer.html`、Pagefind 日期元数据、`seo.html` JSON-LD（优先于原生 `updated`） |

## 多书与多语言

- **一书一 SUMMARY**：多书站点的每本书仍只有一份顶层 `SUMMARY.md`（多语言时每个语言目录各一份）。书与书之间不共享 SUMMARY 条目。
- **顶层目录前缀**：多书站点把每本书放在 `content/<slug>/` 与 `static/<slug>/`，页面 URL 带 `/<slug>/` 前缀；toc 里的 `path`、`key`、`keys` 统一加上 `slug/` 前缀，正文里的 `@/` 链接同步加前缀。
- **`nav_key` 必须同前缀**：页面 front matter 的 `[extra] nav_key` 与 toc 条目的 `key` 必须同时带 `slug/` 前缀。只在 toc 侧加前缀、页面侧保留裸路径会让 active 高亮全部失效。多书合并阶段同步前缀化 `[extra] nav_key`，并用双书站点验证 `alpha/one` 与 `beta/three` 各有一个 `aria-current`。
- **每书一份侧栏**：多书站点写 `toc.doc.<slug>.json`（v1 顶层 `book = <slug>`）；主题按当前页面 `doc.relative_path` 的首段选择侧栏，找不到时回退 `toc.<lang>.json`，再回退 `toc.json`，因此单书站点不受影响。顶层 `title`/`home` 由合并阶段写入 docs.json 的文档标题与本书首页，作为文档描述与首页元数据（`home` 由 `zola-toc` 校验格式）；侧栏不单独渲染书名行（顶部第二行分类条与正文面包屑已经给出书名），同时按 SUMMARY 原样渲染包括首页在内的全部条目，因此书首页条目也在侧栏可见并能在当前页获得 `aria-current="page"`。单书站点省略这两个字段，行为不变。
- **重复 key 报错**：同一站点内 `content/` 的页面路径（即 `key`）必须唯一；两本书的 slug 重复、SUMMARY 中同一文件重复出现、多条条目指向同一 key，都属于内容错误，按 `GB004` 失败而不是后者覆盖前者。
- **多语言（`LANGS.md`）**：`* [简体中文](zh/)` 这类条目定义语言目录与显示名；语言码必须匹配 `^[A-Za-z0-9][A-Za-z0-9_-]*$` 且不是 `.`/`..`。默认语言取预设的 `default_language`（必须与某个目录一致），未配置时取第一条。默认语言落在无后缀路径，其余语言写成 Zola 译文文件（`page.<lang>.md`、`_index.<lang>.md`）。
- 每种语言生成自己的侧栏：`toc.<lang>.json` 只含该语言 SUMMARY 里的条目，缺译文的条目不出现，避免链接到未翻译页面；全局 `toc.json` 的 `titles` 保留各语言标题并回退默认语言。
- 每种语言生成自己的订阅文件：转换器启用 feed 时写出 `generate_feeds = true` 与 `feed_filenames = ["rss.xml", "atom.xml", "feed.json"]`（顶层与每个 `[languages.<code>]` 都写，Zola 不把这两项继承给语言表；单书生成 `["feed.xml", "atom.xml", "feed.json"]` 以兼容历史链接），原生产出 RSS 2.0 的 `rss.xml`（`templates/rss.xml`，`templates/feed.xml` 保留为兼容包装）、Atom 1.0 的 `atom.xml`（`templates/atom.xml`，恒含 feed 级与 entry 级 `<author>`）与 JSON Feed 1.1 的 `feed.json`（`templates/feed.json`）；构建脚本再以不限深度的 `find` 为每份 `rss.xml` 生成同目录 `feed.rss` 与 `feed.xml` 兼容别名（`feed.rss` 仅在站点仍手写 `["feed.xml", …]` 时由 `feed.xml` 反向补齐），`FEED_RSS_ALIAS=0` 可关闭。
- 带日期的页面在第一个顶层段落之后由转换器插入 `<!-- more -->` 摘要标记：Zola 据此生成 `page.summary`，三个 feed 模板只输出摘要而不是整页 HTML；分区正文、无日期页面保持不变。

## 确定性与 `--check`

- **逐字节可复现**：同一书稿、同一配置、同一 Git 历史下，连续两次构建的产物必须逐字节一致。已知的不确定来源必须显式处理：
  - Git 提交时间：浅克隆会让所有页面落到同一时间；需要日期时要求完整历史，或显式 `--no-git` 关闭日期。关闭后 `date`/`updated` 不写出，而不是写“当前时间”。
  - 符号链接主题目录：链接目标必须记录在诊断里，产物内容本身不依赖绝对路径。
  - 遍历顺序：目录遍历与 JSON 序列化顺序固定（字典序或 SUMMARY 顺序），不依赖文件系统返回顺序。
  - 机器相关字段：产物里不得出现绝对路径、主机名、用户名或时间戳（构建时间不写入产物）。
- **`--check`**：`nav --check` 重新生成一遍，与现有输出逐字节比较；有差异即失败。`parity manifest|check` 生成或校验逐文件 sha256 清单，`build --parity <参考产物>` 在构建后与参考树比对（`--parity-eol` 先统一换行），有差异时退出 1。这些模式同时校验生成物与 `SUMMARY.md` 同步，防止“改了目录忘了重生成”。
- **输出目录纪律**：输出必须落在独立的生成目录；`--output` 不得与 `--source` 互相包含（双向检查），不得是符号链接，也不得包含当前工作目录、主题目录或书稿目录。覆盖非空输出目录必须显式 `--force`，且 `--force` 只清理本命令生成的条目，不删 `themes/`。
- **只读保证**：参考实现从不把大小写修正写回书稿；`normalize_source_case` 只做审计与报告，链接在生成产物里归一化。

## 诊断与退出码

**退出码**：

| 码 | 含义 | 典型场景 |
| -- | ---- | -------- |
| 0 | 成功（允许存在 warning） | 正常构建 |
| 1 | 内容或契约错误 | SUMMARY 缺失、条目全部失效、重复 key、生成物校验失败 |
| 2 | 用法错误 | 缺少 `--source`/`--output`、未知选项、非法取值 |
| 3 | 不安全输入被拒绝 | 路径越界、符号链接外指、输出目录重叠；`nav` 遇到危险 scheme（`build` 会把 `GB002` 降级为 warning 并继续，退出码 0） |

`gitbook2zola nav` 与 `build` 已实现 `GB001`–`GB009`、行式/JSON Lines（`nav --format json` 输出 JSON Lines）、按码摘要与退出码分层。

**诊断码**（实现稳定输出这些前缀）：

| 码 | 级别 | 含义 |
| -- | ---- | ---- |
| `GB001` | error | 路径越界：源文件或输出路径逃出允许根，或符号链接指向书稿之外 |
| `GB002` | error（`nav`）/ warning（`build`） | 危险 scheme：`javascript:`、`data:`（非图片）、`vbscript:`、`file:` 等；`build` 先将危险链接替换为 `#`/丢弃再把该诊断降级为 warning，`nav` 保持 error 并退出 3 |
| `GB003` | warning | 缺失锚点：目标页面没有对应标题 ID，链接已降级 |
| `GB004` | error | 重复 key：两个页面或两条条目映射到同一 `key` |
| `GB005` | error | SUMMARY 引用了不存在的文件，或目标不是小写 `.md` |
| `GB006` | warning | 资源未解析：图片或附件找不到，保留原样 |
| `GB007` | warning/error | 大小写冲突：同一目录存在仅大小写不同的文件；能精确匹配时 warning，无法唯一解析时 error |
| `GB008` | warning | 未支持或无法识别的 SUMMARY 语法：`###`、无法识别的行、空标题、未闭合围栏、空分组等 |
| `GB009` | warning | 分隔线已丢弃（TOC v1 不表达） |

**输出格式**：默认行式输出（`错误码 级别 路径:行 说明`）；`--format json` 输出 JSON Lines，一行一个诊断对象：

```json
{"code":"GB003","severity":"warning","path":"content/guide/a.md","line":42,"message":"锚点 #old-id 在目标页面不存在，链接已降级为页面链接"}
```

构建结束打印摘要：页数、section 数、分组数、诊断计数（按码统计）、是否发生降级。摘要不得只打印“Done”而不给出计数。

## 明确不做

- **GitBook 专属语法**：`{% hint %}`、`{% tabs %}`、`{% content-ref %}`、`{% include %}`、变量替换（`{{ book.foo }}`）、`page.history`、GitBook 插件钩子。遇到这些语法只报告“未支持语法”，不尝试等价转换；需要等价效果的作者改写成标准 Markdown、GitHub 提示块（`> [!TIP]`）或主题提供的静态组件。
- **客户端路由**：不生成 SPA 路由、不做前沿导航（prefetch）、不拦截点击。
- **运行时 JS 转换**：不在浏览器里改写链接、注入目录或修复锚点；所有转换在构建期完成。
- **GitBook 在线编辑/评论**：不迁移 GitBook 的编辑入口与评论组件。
- **Zola 核心补丁**：不修改、不 fork Zola，不依赖未发布的 Zola 特性。

## 与 toc.schema.json 的对应关系

| 契约字段 | 主题消费点 | 语义 |
| -------- | ---------- | ---- |
| `version` | 校验与迁移 | 固定 `1` |
| `book` | 文件名/校验器约定 | 与 `toc.doc.<slug>.json` 的 `<slug>` 一致；主题本身不读取该字段，一致性由导入器/校验器保证 |
| `groups[].title` / `titles` | 分组标题 | 当前语言缺键回退 `title` |
| `groups[].root` | 根组包装标记 | 为 `true` 时主题隐藏分组标题行、直接渲染条目；转换器在唯一的 SUMMARY `#` 包装组上写 `true`，普通 `##` 分组不写 |
| `groups[].link` | 分组标题链接 | `@/…md` 站内页面路径；主题把标题渲染为链接。多书聚合首页用它把书名分组直接指向书首页，此时可省略 `items` |
| `groups[].collapsed` | 初始折叠 | 当前页所在分组强制展开 |
| `groups[].keys` | 分组高亮 | 后代命中即 `has-active` |
| `items[].path` | `get_url`/`get_page` | `@/` 内部路径，按语言解析 |
| `items[].href` | 外链 | scheme 白名单，新窗口打开 |
| `items[].key` / `keys` | `aria-current`、分支高亮 | 与 `[extra] nav_key` 比较 |
| `items[].collapsed` | 条目折叠 | 当前分支强制展开 |
| `items[].children` | 递归渲染 | 子条目，出现时数组不得为空 |
| `items[].title` | 必填 | 非空纯文本；缺标题的条目直接校验失败 |

`site.schema.json` 的字段不是主题的直接输入，也不被当前 Rust 实现读取；它是 1.x TS 导入器使用的归一化站点描述 v1 契约，保留作历史文档。当前机读契约是 [`schema/preset.schema.json`](../../schema/preset.schema.json)（单书 `--preset`；`preset::from_json` 对顶层三个键做类型校验）与多书 `site.toml`（由 `multidoc/site.rs` 解析校验）。当前输入形状：

- 单书 `--preset <json>`：顶层只识别 `title`、`description`、`default_language`（字符串），其余键原样落入生成的 `[extra]`（如 `nav[].text/link`、`social_links`、`edit_link_pattern`、`i18n`、`language_names`）；未知键不拒绝（供主题选项透传）。
- 多书 `--site-config <site.toml>`：顶层站点身份与构建输入，主题覆盖写 `[extra]`，可选 `[zola]` 表按白名单校验（`docs`/`workflows` 文档另有说明）。

历史 `site.schema.json` 与 Zola 配置的对应关系（仅供迁移旧配置参考）：

| `site.schema.json` | 生成配置 | 说明 |
| ------------------ | -------- | ---- |
| `brand` | `title` / `[languages.<lang>].title` | 默认语言写顶层 `title`，其他语言写语言表。`[extra] site_title` 只在预设显式给出非空值时写出：主题把空串视为未设置并回退 `config.title`，所以不写它不会遮住语言标题 |
| `tagline` | `description` / `[languages.<lang>].description` | 写 Zola 原生字段；主题 `base.html` 读 `config.description` |
| `license` | `[extra.footer] copyright` | 原样渲染，不参与链接重写 |
| `github` | `[extra] edit_link_pattern` 的默认基址 | 与 `edit_base` 同时存在时 `edit_base` 优先 |
| `logo` / `logo_dark` | `[extra] logo` / `logo_dark` | 站内静态路径 |
| `og_image` | `[extra] og_image` | 根相对或 https |
| `nav[].path` | `[extra].nav[].link = "@/..."` | 站内链接 |
| `nav[].url` | `[extra].nav[].link = "https://..."` | 外链 |
| `nav[].labels` | `[extra].nav[].text` / `texts` | 默认语言写 `text`，多语言写 `texts` |
| `nav[].items` | `[extra].nav[].items` | 纯分组，v1 不允许链接与分组同时存在 |
| `nav[].target` / `rel` / `noIcon` / `activeMatch` | 同名 | 语义与主题组件一致 |

## 1.x 旧数据迁移

> **实现状态（2026-12-25 核实，2026-12-26 复核）**：当前 Rust 单书与多书构建器直接输出符合 `toc.schema.json` 的 v1 数据——顶层带 `"version": 1`（多书 `toc.doc.<slug>.json` 另带 `book`、`title`、`home`），`key`/`keys`/`[extra] nav_key` 统一为与 `doc.relative_path` 一致的带 `.md` 逻辑路径（`README.md` → `_index.md`），`href` 仅限 `http`/`https`/`mailto`/`tel` 小写 scheme 或允许范围的 `/` 路径，纯链接叶子项省略 `children` 空数组，`href` 不带 `children`，且在落盘前统一通过 `zola_toc::TocDocument::validate()` 校验。下表与迁移步骤只适用于仓库中手写维护或 1.x 旧版遗留的 `toc.*.json`；主题模板仍兼容未迁移的 1.x `key`（不含 `.md`）以保证存量站点平滑过渡。

| 项 | 1.x 旧数据 | v1 契约 |
| -- | -------- | ------- |
| 顶层字段 | 只有 `groups` | 必须有 `version: 1`；多书文件加 `book` |
| `key`/`keys` | 不带 `.md`（`guide/gitbook`） | 与 `doc.relative_path` 一致，带 `.md`（`guide/gitbook.md`） |
| 空数组 | 每个条目都写 `children: []`、`keys: []` | 纯链接条目省略空数组；`children` 出现时必须非空 |
| 分隔线 | 忽略，不生成条目 | v1 仍不表达，导入器丢弃并给低级别诊断；`separator` 不是 v1 字段 |
| `href` scheme | 允许协议相对 `//`，不支持 `tel:` | 只允许 `http`/`https`/`mailto`/`tel` 或站内根相对 |
| 空分组 | 无约束 | 每组必须有非空 `items` 或 `link`；条目必须带 `title`，并至少有 `path`/`href`/`children` 之一 |

迁移步骤（逐个手动执行，禁止批量脚本替换后直接上线）：

1. 顶层补 `"version": 1`；`toc.doc.<slug>.json` 还要补 `"book": "<slug>"`。
2. 给所有页面的 `[extra] nav_key` 与 toc 的 `key`/`keys` 追加 `.md` 后缀；`README.md`/`index.md` 映射为 `_index.md`，不要写成 `README.md`；根 section 的 `nav_key` 同步改成 `_index.md`（或直接省略，让模板回退）；多语言站写默认语言的逻辑路径，不写 `.<lang>.md`。旧数据里裸 key（例如 `sub/README`）要整体迁移，不能只改根 section，否则非根页面的 active 高亮会失效。
3. 删除纯链接条目的空 `children: []` 与空 `keys: []`；保留有子项条目的数组。
4. 删除 SUMMARY 分隔线（v1 不表达 `separator`）；导入器只报告低级别诊断，不生成条目。
5. 把 `//host/path` 形式的 `href` 改成 `https://host/path`。
6. 用 `toc.schema.json` 校验：在仓库里跑 `cargo run -p zola-sep-qa`（主题 fixture 会加载 `toc.schema.json` 的形状并断言字段），或用任意支持 draft 2020-12 的校验器；仓库工具链本身不使用 Python、Node 或 Bun。
7. 重新构建站点，逐项比对侧栏高亮、分组展开与翻页，确认导航行为与迁移前一致。

`toc.json`、`toc.<lang>.json` 与 `toc.doc.<slug>.json` 使用同一份 schema，区别只在 `book` 是否出现。

## 参考实现与实测

现有实现：

- [gitbook2zola（Rust CLI）](../../tools/crates/gitbook2zola)：单书转换器。解析 SUMMARY、生成 toc 与 front matter、改写链接与资源、按上游默认主题规则编号标题并写显式锚点、生成 `zola.toml`/`pagefind.yml`/`build.sh`。
- [gitbook2zola-core::multidoc](../../tools/crates/gitbook2zola-core/src/multidoc)：多书合并。逐本调用转换器，前缀化 `@/` 链接与 toc，重映射旧锚点，修补围栏代码块与空链接，生成聚合站配置与 `toc.doc.<slug>.json`。
- 预设：[presets/freebsd.json](../../presets/freebsd.json) 提供标题、导航、社交链接、统计与编辑链接。

2026-12-08 对 FreeBSD 书稿（`freebsd-ask-src` commit `b388562`）实测，Windows，Zola 0.23.6（当时的 1.x TS 转换器）：

| 阶段 | 指标 | 数值 |
| ---- | ---- | ---- |
| 转换器 | 页面 / 侧栏分组 | 257 / 48 |
| 转换器 | 耗时 | 16.7 s |
| `zola build` | 页面 / section | 256 / 47 |
| `zola build` | 耗时 | 2.9 s（文件系统缓存已热） |
| 产物 | `public/` 体积 | 320 MB |
| 产物 | 唯一图片 URL | 855 |
| 资产 | `.gitbook/assets` | 233 MB，全量复制 |

口径说明：转换器统计的“页面”包含未列入 SUMMARY 的 Markdown，因此比 `zola build` 的页面数多；`zola build` 的 section 数不含根 section。两者不能混用。转换耗时受文件系统缓存影响，CI 只把它当相对回归指标，不作硬阈值。上表是 1.x 时代的基线，只作历史对照，不再保证与当前 Rust 输出逐字节一致；当前实现的正确性由 `zola-sep-qa` 的 142 条断言与 `parity check --normalize-eol` 对实际产物清单的比对校验。

## 相关

- [站点配置契约（schema/site.schema.json）](../../schema/site.schema.json)
- [侧栏数据 schema](../../schema/toc.schema.json)
- [无 Node 工具链契约（no-node.md）](no-node.md)
- [升级预演手册](../upgrade-playbook.md)
- [仓库规则](../../AGENTS.md)
