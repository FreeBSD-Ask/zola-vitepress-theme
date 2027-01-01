+++
title = "外观与无障碍"
description = "三态外观切换、键盘与焦点管理、WCAG AA 配色、减少动效与无障碍验收结果。"
date = 2026-12-22
weight = 5
[extra]
nav_key = "showcase/accessibility"
edit_path = "showcase/accessibility.md"
+++

# 外观与无障碍

主题把外观切换、键盘操作与对比度当作功能的一部分，而不是可选的补丁。这一页说明实现了什么、如何验证，以及你可以依赖哪些行为。

<!-- more -->

## 三态外观切换

顶栏右侧的外观按钮在**浅色 / 跟随系统 / 深色**之间切换：

- 存储值是 `light`、`auto` 或 `dark`，未知或缺失的值按 `auto` 处理；
- `auto` 跟随 `prefers-color-scheme` 并实时响应系统切换；
- 桌面端展开为带勾选的菜单，移动端是三个分段按钮，均支持方向键、`Home`/`End`、`Escape` 与焦点回收；
- 首屏在 CSS 加载前由内联脚本写入 `.dark` 类与 `color-scheme`，代码块配色不会先亮后暗。

按钮名称与提示文案全部可配置：`dark_mode_switch_label`、`light_mode_option`、`auto_mode_option`、`dark_mode_option`、`light_mode_switch_title`、`dark_mode_switch_title`、`auto_mode_switch_title`、`appearance_label_separator`。中文站把分隔符配成全角冒号后显示为“主题：跟随系统”。

## 键盘与焦点

| 场景 | 行为 |
| ---- | ---- |
| 跳到正文 | 第一个 Tab 焦点是“跳到主要内容”链接，目标 `#VPContent` 可聚焦 |
| 顶栏菜单 / 分类条下拉 | 悬停或点击展开；`Escape` 关闭并把焦点还给触发按钮；点击外部关闭 |
| 移动端抽屉 / 侧栏 | 打开时焦点限制在面板内，背景内容 `inert`，关闭后恢复焦点 |
| 搜索弹窗 | `Ctrl K` / `⌘ K` 打开；方向键选择、`Enter` 打开、`Escape` 关闭；正文与侧栏 `inert` |
| 右侧大纲 | 当前标题随滚动高亮；移动端“此页目录”下拉同样支持 `Escape` |
| 代码复制 | 按钮有可访问名称，复制结果通过 `role="status"` 的 `aria-live` 区域播报“已复制” |
| 表格横向滚动 | 容器可聚焦，名称取 `table_scroll_label` |

## 对比度与配色

参考站原来的品牌色 `#ff0072` 在白底上只有 3.82:1，放在浅粉底（侧栏当前项 `#fff1f4`）上只有 3.48:1，作为按钮底色配白字也不达标。主题改用最接近且达标的粉色 `#dc0062`：

<div class="demo-swatches">
<div class="demo-swatch" style="--swatch: #dc0062">品牌色 #dc0062 · 白底 4.98:1</div>
<div class="demo-swatch" style="--swatch: #b8004f">悬停 #b8004f</div>
<div class="demo-swatch" style="--swatch: #a30045">按下 #a30045</div>
<div class="demo-swatch" style="--swatch: #3dd68c">夜间品牌色 #3dd68c</div>
</div>

代码高亮使用 `github-light-high-contrast` / `github-dark-high-contrast`；焦点环覆盖链接、`role="button"` 的搜索按钮与侧栏箭头；`prefers-reduced-motion` 下停掉过渡动画。

> **目录选中项对比度**
>
> 左侧目录选中项使用 `#d0005c` 文字配 `#fff1f4` 底色（约 4.99:1），右侧目录选中项使用 `#c5005a` 文字配 `#ffe0e7` 底色（约 4.85:1），两侧 14px 文字均满足 WCAG AA 的 4.5:1 要求。早期按参考站保留的 3.1–3.5:1 例外已取消。

## 语义与结构

- 每个页面只有一个 H1；标题层级不跳级。标题锚点是 `aria-hidden="true"` 的装饰性链接（不进入 Tab 顺序与无障碍树），语义由标题本身承担，需要带名称的永久链接时由站点覆写 `templates/anchor-link.html`。
- 正文图片必须有 `alt`；独立图片的 `alt` 非空时自动生成图注。
- 搜索结果摘要只保留无属性的 `<mark>`；其余 DOM 写入使用 `textContent` / `createElement`。
- 搜索框、语言切换、外观切换、导航与大纲都有 `aria-label` 或 `aria-labelledby`，语言文案随当前语言切换。
- 界面文案的中文翻译完整覆盖全部键；新增键由 `cargo run -p xtask -- check-ui-strings` 检查键集一致。

## 验收

构建产物通过两类检查：

- `zola-sep-audit --strict`：每页 H1 数量、标题顺序、重复 ID、链接与锚点、图片 `alt`、SRI、CSS 引用与文档规范；
- `zola-sep-e2e`：全部页面 × 桌面（1440×900）与移动（390×844）视口，控制台零告警/零错误、无失败请求；`zola-sep-e2e` 的线上模式用同一套检查覆盖实际部署。

历史上还用 axe-core 4.14.1 对演示站 9 页 × 明暗 2 套共 18 个组合做过测量，四类 WCAG A/AA 违规全部归零；主题的配色与标记在那之后保持同样的约束。
