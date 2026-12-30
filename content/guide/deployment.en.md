+++
title = "Deployment"
description = "Deploy the theme site or GitBook books to GitHub Pages, Vercel and Netlify: the commit-pinned deploy-pages.yml reusable workflow, composite actions, the multi-book workflow and the release pipeline."
date = 2026-12-22
weight = 3
[extra]
nav_key = "guide/deployment"
edit_path = "guide/deployment.en.md"
+++

# Deployment

The theme offers three deployment entry points; pick one by repository shape:

| Scenario | Entry point | Target |
| ---- | ---- | ---- |
| A plain Zola site (you own `content/` and `zola.toml`) | Build yourself and upload `public/`; see this repository's [Pages workflow](#theme-pages) | Any static host |
| A GitBook book repository (root `SUMMARY.md`) | Reusable workflow `deploy-pages.yml` (pinned to a commit SHA) or composite action `build` | GitHub Pages; Vercel, Netlify, scripts |
| A multi-book repository (`docs.json` + `sources/` + `site.toml`) | Reusable workflow `deploy-multidoc.yml` (pinned to a commit SHA) or composite action `build-multidoc` | Vercel (deploy branch) or build only |

All three share the same implementation in `scripts/ci-build.sh`: install pinned Zola, the extended Pagefind binary and `gitbook2zola` (release asset with SHA-256 verification, which also ships `zola-sep-audit`; `GITBOOK2ZOLA_FROM_SOURCE=1` or a missing asset builds both binaries from the checked-out theme source), convert, run `zola check --skip-external-links`, run the generated `build.sh` (Zola build, depth-unlimited `feed.rss`/`feed.xml` compatibility aliases for every `rss.xml` and Pagefind index), and finally run the blocking `zola-sep-audit` on the built output (a missing binary is a hard failure).

## Reusable workflow deploy-pages.yml {#deploy-pages}

### Minimal workflow

Prerequisites: the book repository has `SUMMARY.md`, and **Settings → Pages → Build and deployment → Source** is set to **GitHub Actions**. Create `.github/workflows/deploy.yml`:

```yaml
name: Deploy
on:
  push:
    branches: [main]
  workflow_dispatch:
permissions:
  contents: read
  pages: write
  id-token: write
jobs:
  deploy:
    uses: FreeBSD-Ask/zola-vitepress-theme/.github/workflows/deploy-pages.yml@a820a0a44f784e85e650f1f88804732883cff4ac # v1.2.0
```

`uses:` ends in the 40-character commit SHA of the `v1.2.0` release; the trailing comment records the version. A reusable workflow must be pinned to a full commit SHA rather than the moving `v1` tag: tags can be moved server-side, and an unpinned tag triggers GitHub code scanning's `actions/unpinned-tag` alert. See [Theme versions, tags and commit SHAs](#versions) for resolving and upgrading.

The caller job must grant `pages: write` and `id-token: write` (needed by the deploy job) and `contents: read` for checkout. The called workflow itself only requests `contents: read` and `pages: read`; its deploy job requests `pages: write` and `id-token: write`.

### Inputs and outputs

| Input | Default | Description |
| ---- | ---- | ---- |
| `source` | `.` | Directory containing `SUMMARY.md` |
| `summary` | `SUMMARY.md` | SUMMARY path relative to `source` |
| `preset` | empty | Site preset JSON: title, navigation, social links, edit link, language |
| `site-assets` | empty | Directory whose regular files are copied to the generated `static/` root |
| `language` | `auto` | Default language code; `auto` detects it from the title, an explicit preset `default_language` wins |
| `base-url` | empty | Override the Pages base URL (custom domain, subpath sites) |
| `theme-ref` | empty | Theme revision (branch, tag or commit SHA); defaults to the commit that defines the called workflow |

Output: `page_url`, the deployed site URL.

### What the workflow does

1. Checks out the book with `fetch-depth: 0` (page dates come from full git history; a shallow clone collapses every date to one timestamp).
2. Resolves the theme revision from `job.workflow_repository` and `job.workflow_sha` — the workflow commit the caller pinned (the 40-character SHA after `@` in `uses:`), not the tip of the theme's `main`. `theme-ref` overrides it.
3. Runs `actions/configure-pages`, normalises the reported URL to `https://` and strips the trailing slash.
4. Runs the `build` composite action: installs pinned Zola 0.23.6, the extended Pagefind 1.6.0 and `gitbook2zola`, converts the book, checks internal links and executes the generated `build.sh`.
5. Uploads the Pages artifact and deploys it with `actions/deploy-pages`. The deploy step disables a Node.js `DEP0040` deprecation notice emitted by the bundled client (unfixed upstream).

### Theme versions, tags and commit SHAs {#versions}

A reusable workflow must be referenced by **full commit SHA**: `uses: …@<40-char SHA> # v1.x.y`. GitHub code scanning rule `actions/unpinned-tag` only accepts full commit SHAs; tags (including `v1`, and even `v1.x.y`) can be moved server-side, while a commit SHA maps one-to-one to the exact workflow file that runs and is the only immutable reference against supply-chain substitution.

The release pipeline (`.github/workflows/release.yml`) maintains three kinds of references:

- `v1.x.y`: tags marking a concrete release and the entry point for resolving its commit SHA; do not put them directly in `uses:`.
- `v1`: the moving major tag, force-moved to every new `v1.x.y` release commit and kept only for backward compatibility; referencing `@v1` lets the workflow change without review in this repository and triggers the code scanning alert.
- Commit SHAs: the only reference callers should use, with the version in a trailing comment (for example `# v1.2.0`); pass `theme-ref` to switch the theme revision only for a test.

Reusable workflows are referenced by repository path plus `@commit SHA`; the GitHub Release and version tags are their formal release mechanism (GitHub has no Marketplace listing for reusable workflows — Marketplace only accepts Actions with a root `action.yml`).

Resolve and verify the commit SHA of a release tag (`commits/<ref>` resolves both lightweight and annotated tags):

```sh
gh api repos/FreeBSD-Ask/zola-vitepress-theme/commits/v1.2.0 --jq .sha
# a820a0a44f784e85e650f1f88804732883cff4ac
```

When the output matches the theme repository's Tags page, put it into `uses:` and update the `# v1.x.y` comment; full steps are in [Upgrading](@/guide/upgrade.md#workflow-pinning). The examples in this page are pinned to the `v1.2.0` commit at the time of writing; refresh the SHA and comment when a new release is cut.

To publish, run the **Release** workflow manually with a version (for example `1.0.1`) or push a `v*` tag. The release job:

- builds `gitbook2zola` for Linux x86_64/aarch64 (musl), macOS x86_64/aarch64, Windows x86_64 and FreeBSD x86_64; macOS aarch64 is cross-compiled on an Intel runner and verified with `lipo`;
- writes `SHA256SUMS` and creates SLSA build provenance with `actions/attest-build-provenance`;
- creates or updates the GitHub Release, uploads every asset and moves the `v1` tag.

`.gitbook2zola-version` pins the converter version consumers download by default. `scripts/install-gitbook2zola.sh` downloads the matching asset and verifies its SHA-256; a missing asset or unsupported platform exits non-zero so callers can fall back to building from source.

## Composite actions {#composite-actions}

| Action | Inputs | Outputs |
| ------ | ------ | ------ |
| `.github/actions/build` | `source`, `summary`, `output`, `base-url`, `theme-path`, `preset`, `site-assets`, `language` | `site`: absolute path of the built `public/` directory |
| `.github/actions/build-multidoc` | `config`, `sources`, `output`, `base-url`, `site-config`, `site-assets`, `theme-path` | `site`: generated site source root; `public`: built output |

`theme-path` points at the theme checkout (default `themes/zola-vitepress-theme`, matching the submodule). Any CI can reuse them:

```yaml
- uses: actions/checkout@v7
- uses: actions/checkout@v7
  with:
    repository: FreeBSD-Ask/zola-vitepress-theme
    path: .theme
- id: build
  uses: ./.theme/.github/actions/build
  with:
    base-url: https://example.com
    preset: deploy/preset.json
{% raw %}
# ${{ steps.build.outputs.site }} is the directory to publish (Pagefind index included)
{% endraw %}
```

When `output` is empty the generated site goes under `RUNNER_TEMP` so it cannot overlap the source checkout (the converter rejects an output overlapping `--source`).

## Multi-book deploy-multidoc.yml {#multidoc}

The aggregator layout is `docs.json` (book list), `sources/` (one submodule per book), `site.toml` (site configuration), `static/` (site assets) and `themes/zola-vitepress-theme` (theme submodule):

```yaml
name: Sync and deploy
on:
  push:
    branches: [main]
  schedule:
    - cron: "*/30 * * * *"
  workflow_dispatch:
permissions:
  contents: write
  statuses: read
jobs:
  deploy:
    uses: FreeBSD-Ask/zola-vitepress-theme/.github/workflows/deploy-multidoc.yml@a820a0a44f784e85e650f1f88804732883cff4ac # v1.2.0
    with:
      base-url: https://doc.bsdcn.org
```

`uses:` is pinned to the release commit SHA with the version in a trailing comment (same rule as [Theme versions, tags and commit SHAs](#versions)). The pinned SHA constrains the reusable workflow file itself; the theme code for a multi-book site comes from the `themes/zola-vitepress-theme` submodule, which the sync stage still follows `main` for via `.gitmodules` `branch = main`, so routine theme updates do not require changing this SHA.

| Input | Default | Description |
| ---- | ---- | ---- |
| `base-url` | required | Absolute URL of the deployed site |
| `deploy` | `true` | Push the generated sources to the deploy branch; `false` builds only |
| `deploy-branch` | `zola-site` | Branch Vercel builds from |
| `theme-path` | `themes/zola-vitepress-theme` | Theme submodule path |
| `docs` | `docs.json` | Book list path |
| `site-config` | `site.toml` | Project configuration path |
| `site-assets` | `static` | Directory copied to the generated `static/` root |

The workflow has three stages: **sync** (on `main` only) updates every submodule to the branch recorded in `.gitmodules`, commits and pushes changed pointers; **build** builds the aggregate site with `build-multidoc` and uploads artifacts; **publish** force-pushes the generated sources (without `public/`, `.build/` or theme files; the theme is a gitlink) to `deploy-branch` for Vercel, skipping when nothing changed unless the previous Vercel state was a failure.

### Submodules must specify main {#submodule-main}

Every content submodule and the theme submodule should record its branch in `.gitmodules`:

```ini
[submodule "sources/handbook"]
	path = sources/handbook
	url = https://github.com/FreeBSD-Ask/Handbook.git
	branch = main
```

Add new submodules with `-b main`:

```sh
git submodule add -b main https://github.com/FreeBSD-Ask/Handbook.git sources/handbook
```

Or set the branch on an existing submodule:

```sh
git submodule set-branch -b main sources/handbook
git add .gitmodules && git commit -m "track main in submodules"
```

The sync stage only reads `submodule.<name>.branch`; without it the workflow falls back to `origin/HEAD` and prints a warning. For the theme submodule `branch = main` also decides what `git submodule update --remote` tracks; for content submodules it makes the scheduled sync follow each repository's `main` explicitly instead of relying on a default-branch guess.

## This repository's Pages site {#theme-pages}

`https://docs.bsdcn.org/zola-vitepress-theme/` is this repository: `.github/workflows/pages.yml` builds the root `content/`, `zola.toml`, `sass/` and `static/` directly, with no book checkout. It checks out the repo, installs Rust, Zola 0.23.6 and the extended Pagefind, resolves the Pages URL, runs `zola check --skip-external-links`, builds with `cargo run --release -p xtask -- build --base-url <url>` (Zola build, `feed.rss`, Pagefind index), runs `zola-sep-audit` (including `--strict`) and `zola-sep-e2e` (zero console warnings/errors, no failed requests), then uploads `public/` and deploys it. A site that owns its Zola configuration can use the same workflow without the Rust audit steps.

## FAQ {#faq}

**Pages deploy fails or the site is 404**: make sure Settings → Pages uses GitHub Actions as the source and the caller workflow grants `pages: write` and `id-token: write`. Project sites on a custom domain live at `https://<domain>/<repo>/`; `base_url` must match.

**Links point at the wrong domain or path**: pass `base-url` when using a custom domain or proxy. The workflow converts `http://` to `https://` and strips trailing slashes.

**Every “last updated” timestamp is identical**: the clone was shallow. The workflow sets `fetch-depth: 0`; keep full history in custom pipelines too.

**Search returns nothing or reports a missing index**: Pagefind did not run after the build. Chinese, Japanese and Thai need `pagefind_extended`; the generated `build.sh` prefers it and warns when falling back to standard `pagefind`.

**`install-gitbook2zola.sh` cannot download**: there is no release asset for the platform or `.gitbook2zola-version` points at an unpublished version. The script verifies SHA-256 and exits non-zero; the composite action falls back to a source build when Rust is available, otherwise it fails with a clear message.

**Submodule updates are not picked up**: check that `.gitmodules` has `branch = main` and look for “configured branch unavailable” warnings in the sync job log. Triggering the workflow manually (`workflow_dispatch`) re-runs the sync immediately.

**Code scanning reports `actions/unpinned-tag`**: the caller references the reusable workflow as `@v1` or `@v1.x.y`. Replace it with the 40-character commit SHA and a trailing version comment; see [Theme versions, tags and commit SHAs](#versions).
