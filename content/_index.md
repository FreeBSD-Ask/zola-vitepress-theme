+++
title = "简介"
sort_by = "weight"
[extra]
layout = "home"
nav_key = "_index"
edit_path = "_index.md"

[extra.hero]
name = "Zola 文档主题"
text = "为技术文档而生的 Zola 主题"
tagline = "VitePress 风格版式、原生多语言、GitBook 导入与开箱即用的部署工作流。零 Node.js、零打包步骤，只依赖 Zola 与 Pagefind 两个可执行文件。"
actions = [
  { text = "快速开始", link = "@/guide/getting-started.md", theme = "brand" },
  { text = "能力演示", link = "@/showcase/_index.md", theme = "alt" },
  { text = "部署文档", link = "@/guide/deployment.md", theme = "alt" },
]

[[extra.features]]
title = "版式与导航"
details = "吸顶顶栏、左侧目录、右侧大纲、面包屑、翻页与页脚；下拉导航、第二行分类条与溢出菜单一应俱全。"
icon = { svg = "<svg viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\" aria-hidden=\"true\"><rect x=\"3\" y=\"4\" width=\"18\" height=\"16\" rx=\"2\"></rect><path d=\"M3 9h18M9 9v11\"></path></svg>" }
link = "@/showcase/layout.md"

[[extra.features]]
title = "原生多语言"
details = "使用 Zola 的 languages：语言切换器三种形态、hreflang、逐语言文案与侧栏回退。"
icon = { svg = "<svg viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\" aria-hidden=\"true\"><circle cx=\"12\" cy=\"12\" r=\"9\"></circle><path d=\"M3 12h18M12 3c3 3.5 3 14 0 18M12 3c-3 3.5-3 14 0 18\"></path></svg>" }
link = "@/showcase/i18n.md"

[[extra.features]]
title = "内容与组件"
details = "Markdown、GitHub 提示块、代码块行号与复制、Badge、图片组件、medium-zoom 与 MathJax。"
icon = { svg = "<svg viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\" aria-hidden=\"true\"><path d=\"m8 7-5 5 5 5M16 7l5 5-5 5M13.5 4l-3 16\"></path></svg>" }
link = "@/showcase/content.md"

[[extra.features]]
title = "中文搜索"
details = "Pagefind 扩展版索引，CJK 查询按短语与标题重排；Ctrl K 唤起，懒加载不拖慢首屏。"
icon = { svg = "<svg viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\" aria-hidden=\"true\"><circle cx=\"11\" cy=\"11\" r=\"7\"></circle><path d=\"m20 20-3.5-3.5\"></path></svg>" }
link = "@/showcase/search.md"

[[extra.features]]
title = "GitBook 导入"
details = "读取 SUMMARY.md 生成 toc.json，改写链接与资源，支持 LANGS.md 多语言书与多书聚合。"
icon = { svg = "<svg viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\" aria-hidden=\"true\"><path d=\"M4 5.5A2.5 2.5 0 0 1 6.5 3H20v15H6.5A2.5 2.5 0 0 0 4 20.5z\"></path><path d=\"M4 20.5A2.5 2.5 0 0 1 6.5 18H20v3H6.5A2.5 2.5 0 0 1 4 20.5z\"></path></svg>" }
link = "@/guide/gitbook.md"

[[extra.features]]
title = "开箱部署"
details = "固定到提交 SHA 的可复用工作流 deploy-pages.yml 与多书聚合工作流；固定版本二进制、SHA-256 校验与发布流水线。"
icon = { svg = "<svg viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\" aria-hidden=\"true\"><path d=\"M12 15c-1.5-1.5-2-4-2-6 0-3 2-6 2-6s2 3 2 6c0 2-.5 4.5-2 6z\"></path><path d=\"M9.5 13.5 7 16l1 3 2.5-1.5M14.5 13.5 17 16l-1 3-2.5-1.5\"></path></svg>" }
link = "@/guide/deployment.md"

[[extra.features]]
title = "外观与无障碍"
details = "浅色 / 跟随系统 / 深色三态切换，键盘与焦点管理，WCAG AA 配色与 prefers-reduced-motion。"
icon = { svg = "<svg viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\" aria-hidden=\"true\"><circle cx=\"12\" cy=\"4.5\" r=\"1.8\"></circle><path d=\"M4 8.5h16M12 8.5v5M12 13.5l-3 6M12 13.5l3 6\"></path></svg>" }
link = "@/showcase/accessibility.md"

[[extra.features]]
title = "零运行时依赖"
details = "没有 Node、Bun 或 Python：字体与 MathJax 本地分发，CSS/JS 带 SRI，构建只需 Zola 与 Pagefind。"
icon = { svg = "<svg viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\" aria-hidden=\"true\"><path d=\"M4 18a8 8 0 1 1 16 0\"></path><path d=\"m12 14 4-4\"></path></svg>" }
link = "@/showcase/performance.md"
+++
