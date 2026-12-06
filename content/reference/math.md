+++
title = "数学公式"
date = 2026-12-05
weight = 2
[extra]
nav_key = "reference/math"
edit_path = "reference/math.md"
+++

# 数学公式

行内公式写在美元符号之间，例如 $E = mc^2$，会跟随正文排版。

块级公式使用两个美元符号，单独成段：

$$
\mathrm{Attention}(Q, K, V) = \mathrm{softmax}\left(\frac{Q K^\top}{\sqrt{d_k}}\right) V
$$

矩阵与多行公式同样支持：

<div class="math math-display">$$
\begin{bmatrix} a & b \\ c & d \end{bmatrix}
\begin{bmatrix} x \\ y \end{bmatrix}
=
\begin{bmatrix} ax + by \\ cx + dy \end{bmatrix}
$$</div>

> **注意**
>
> MathJax 只在正文检测到公式分隔符时加载；代码块与行内代码不计入检测。
