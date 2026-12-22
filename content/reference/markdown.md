+++
title = "Markdown 支持"
date = 2026-12-05
weight = 1
[extra]
nav_key = "reference/markdown"
edit_path = "reference/markdown.md"
+++

# Markdown 支持

## 标题与段落

正文段落会自动首行缩进两个字符。标题使用与参考站一致的纯色，标题右侧出现锚点链接。更深的层级按 `##`、`###`、`####` 依次书写。

## 列表与任务

- 无序列表项目
- 第二项，包含 **加粗**、*斜体* 与 `行内代码`
- 第三项

1. 有序列表第一项
2. 有序列表第二项

- [x] 已完成的任务
- [ ] 未完成的任务

## 表格

| 语法 | 说明 |
| ---- | ---- |
| `**加粗**` | 强调 |
| `` `代码` `` | 行内代码 |
| `[文字](链接)` | 链接 |

## 引用与提示

> 普通引用块，可以嵌套。
>
> > 第二层引用。

> [!TIP]
> GitHub 风格的提示块会渲染为带色彩的卡片。

> [!WARNING]
> 警告块使用另一套配色。

## 代码

```sh
% printf 'hello\n'
hello
```

```js
// 注释会保持原样
const message = "hello";
console.log(message);
```

## 脚注与链接

脚注示例[^1]，外链示例 [Zola](https://www.getzola.org/)。

[^1]: 脚注会移到底部，返回按钮使用 🔼。

## 图片

图片点击后会通过 medium-zoom 放大；普通 Markdown 图片按默认方式加载（与参考站一致），需要懒加载时可用 `image` 组件。

![主题 Logo](/logo.svg)
