+++
title = "Getting started"
description = "Install Zola, add the theme as a submodule pinned to main, enable it in zola.toml, preview locally and build for production."
date = 2026-12-05
weight = 1
[extra]
nav_key = "guide/getting-started"
edit_path = "guide/getting-started.en.md"
+++

# Getting started

This page connects a plain Zola site to the theme: add the submodule, write a minimal `zola.toml`, preview locally and build for production. If your book is a GitBook project (`SUMMARY.md`), you can skip installing the theme entirely and use the [reusable deployment workflow](@/guide/deployment.md#deploy-pages).

<!-- more -->

## Requirements

| Dependency | Version | Notes |
| ---- | ---- | ---- |
| Zola | 0.23.6 or newer | Templates use Tera 2.4 component implicit arguments; `min_version` in `theme.toml` is that floor |
| Pagefind | 1.x extended build | Only needed for search; Chinese, Japanese and Thai require `pagefind_extended` |
| Rust | optional | Only to build the converter or tooling from source; normal use and deployment do not need it |

No Node.js, Bun or Python is required: there is no bundler, styles are Sass compiled by Zola, scripts are plain ES2020, and fonts, MathJax and the Pagefind runtime all ship with the theme.

## 1. Add the theme as a submodule (branch main)

From the root of your site repository:

```sh
git submodule add -b main https://github.com/FreeBSD-Ask/zola-vitepress-theme.git themes/zola-vitepress-theme
```

`-b main` writes `branch = main` into `.gitmodules`:

```ini
[submodule "themes/zola-vitepress-theme"]
	path = themes/zola-vitepress-theme
	url = https://github.com/FreeBSD-Ask/zola-vitepress-theme.git
	branch = main
```

Do not omit it. Without `branch = main`, `.gitmodules` records no tracking branch: `git submodule update --remote` has to guess the remote default branch, and the multi-book sync workflow falls back to `origin/HEAD`. The default branch is `main` today, but writing it down keeps remote default-branch changes, mirrors or multi-branch tracking from silently drifting, and keeps the sync script aligned with `git submodule update --remote`.

For an existing submodule without a branch:

```sh
git submodule set-branch -b main themes/zola-vitepress-theme
```

Commit the change to `.gitmodules`. To pin a release instead, check out the tag commit inside the submodule (for example `git -C themes/zola-vitepress-theme checkout v1.3.0`) and commit the pointer. Workflow-based deployments pin the reusable workflow reference to the release commit SHA; pass `theme-ref` only to switch the theme revision temporarily. See [Deployment](@/guide/deployment.md#versions).

## 2. Enable the theme in `zola.toml`

```toml
base_url = "https://example.com"
title = "My docs"
theme = "zola-vitepress-theme"
# The theme's sass/ is always compiled by Zola; compile_sass only controls
# the site's own sass/ directory.
compile_sass = false
default_language = "en"

# Code blocks keep Zola's native pre.giallo structure; these four settings
# pair with the theme's light/dark highlighting.
[markdown.highlighting]
style = "inline"
light_theme = "github-light-high-contrast"
dark_theme = "github-dark-high-contrast"
add_color_scheme = false
data_attr_position = "pre"
```

Fonts, scripts and styles live in `themes/zola-vitepress-theme/static/` and `sass/` and are loaded automatically; do not copy them by hand. `theme.toml`'s `[extra]` is merged recursively under your site `[extra]`, so only override the keys you want. See [Configuration](@/guide/configuration.md) for every option.

## 3. Preview locally

```sh
zola serve
```

`zola serve` reloads templates and content as you edit. The search box needs a Pagefind index, which the dev server does not build; the dialog shows a message until you build for production.

## 4. Production build and search index

```sh
zola build
pagefind_extended --site public
```

`scripts/build-site.sh` combines both steps with depth-unlimited `feed.rss` compatibility aliases for every `rss.xml`/`feed.xml` (set `FEED_RSS_ALIAS=0` to disable) and Pagefind, taking the site directory as its first argument:

```sh
sh themes/zola-vitepress-theme/scripts/build-site.sh .
```

The script only invokes `zola` and `pagefind_extended` (falling back to `pagefind` with a warning). Install the extended binary with the theme's installer, which verifies its SHA-256:

```sh
INSTALL_DIR="$PWD/.local/bin" bash themes/zola-vitepress-theme/scripts/install-pagefind.sh
export PATH="$PWD/.local/bin:$PATH"
```

> **Why the extended build**
>
> The standard Pagefind only splits words on spaces, so a whole Chinese paragraph becomes one giant token and queries return entire pages. The extended build segments Chinese, Japanese and Thai; `scripts/install-pagefind.sh` downloads exactly that binary.

## Next steps

- Configure branding, navigation, footer, languages and feature switches: [Configuration](@/guide/configuration.md)
- Deploy with the reusable workflow or composite actions: [Deployment](@/guide/deployment.md)
- Browse every capability with live examples: [Showcase](@/showcase/_index.md)
- Import a GitBook book: [Migrating from GitBook](@/guide/gitbook.md)
