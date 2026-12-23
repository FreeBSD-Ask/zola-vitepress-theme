+++
title = "Introduction"
sort_by = "weight"
[extra]
layout = "home"
nav_key = "_index"
edit_path = "_index.en.md"

[extra.hero]
name = "Zola Docs Theme"
text = "A documentation theme built for Zola"
tagline = "VitePress-style layout, native multilingual sites, GitBook import and turnkey deployment workflows. No Node.js, no bundler: only Zola and Pagefind are required."
actions = [
  { text = "Get started", link = "@/guide/getting-started.md", theme = "brand" },
  { text = "Showcase", link = "@/showcase/_index.md", theme = "alt" },
  { text = "Deployment", link = "@/guide/deployment.md", theme = "alt" },
]

[[extra.features]]
title = "Layout and navigation"
details = "Sticky header, sidebar, outline, breadcrumbs, pager and footer; dropdowns, a second navigation row and an overflow menu."
icon = { svg = "<svg viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\" aria-hidden=\"true\"><rect x=\"3\" y=\"4\" width=\"18\" height=\"16\" rx=\"2\"></rect><path d=\"M3 9h18M9 9v11\"></path></svg>" }
link = "@/showcase/layout.md"

[[extra.features]]
title = "Native multilingual"
details = "Built on Zola languages: three language-switcher forms, hreflang, per-language strings and sidebar fallback."
icon = { svg = "<svg viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\" aria-hidden=\"true\"><circle cx=\"12\" cy=\"12\" r=\"9\"></circle><path d=\"M3 12h18M12 3c3 3.5 3 14 0 18M12 3c-3 3.5-3 14 0 18\"></path></svg>" }
link = "@/showcase/i18n.md"

[[extra.features]]
title = "Content and components"
details = "Markdown, GitHub alerts, code line numbers and copy buttons, badges, the image component, medium-zoom and MathJax."
icon = { svg = "<svg viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\" aria-hidden=\"true\"><path d=\"m8 7-5 5 5 5M16 7l5 5-5 5M13.5 4l-3 16\"></path></svg>" }
link = "@/showcase/content.md"

[[extra.features]]
title = "Chinese-aware search"
details = "Pagefind extended index with phrase and heading reranking for CJK queries, lazy loaded and bound to Ctrl K."
icon = { svg = "<svg viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\" aria-hidden=\"true\"><circle cx=\"11\" cy=\"11\" r=\"7\"></circle><path d=\"m20 20-3.5-3.5\"></path></svg>" }
link = "@/showcase/search.md"

[[extra.features]]
title = "GitBook import"
details = "Reads SUMMARY.md into toc.json, rewrites links and assets, supports LANGS.md books and multi-book aggregation."
icon = { svg = "<svg viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\" aria-hidden=\"true\"><path d=\"M4 5.5A2.5 2.5 0 0 1 6.5 3H20v15H6.5A2.5 2.5 0 0 0 4 20.5z\"></path><path d=\"M4 20.5A2.5 2.5 0 0 1 6.5 18H20v3H6.5A2.5 2.5 0 0 1 4 20.5z\"></path></svg>" }
link = "@/guide/gitbook.md"

[[extra.features]]
title = "Turnkey deployment"
details = "Commit-pinned reusable workflows deploy-pages.yml and deploy-multidoc.yml, pinned binaries, SHA-256 checks and a release pipeline."
icon = { svg = "<svg viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\" aria-hidden=\"true\"><path d=\"M12 15c-1.5-1.5-2-4-2-6 0-3 2-6 2-6s2 3 2 6c0 2-.5 4.5-2 6z\"></path><path d=\"M9.5 13.5 7 16l1 3 2.5-1.5M14.5 13.5 17 16l-1 3-2.5-1.5\"></path></svg>" }
link = "@/guide/deployment.md"

[[extra.features]]
title = "Appearance and accessibility"
details = "Light, system and dark modes, keyboard and focus management, WCAG AA colours and reduced-motion support."
icon = { svg = "<svg viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\" aria-hidden=\"true\"><circle cx=\"12\" cy=\"4.5\" r=\"1.8\"></circle><path d=\"M4 8.5h16M12 8.5v5M12 13.5l-3 6M12 13.5l3 6\"></path></svg>" }
link = "@/showcase/accessibility.md"

[[extra.features]]
title = "Zero runtime dependencies"
details = "No Node, Bun or Python: local fonts and MathJax, SRI on CSS and JS, a build that needs only Zola and Pagefind."
icon = { svg = "<svg viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\" aria-hidden=\"true\"><path d=\"M4 18a8 8 0 1 1 16 0\"></path><path d=\"m12 14 4-4\"></path></svg>" }
link = "@/showcase/performance.md"
+++
