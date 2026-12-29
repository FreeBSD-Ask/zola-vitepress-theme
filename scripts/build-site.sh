#!/bin/sh
# Unified site build: Zola -> feed.rss alias -> Pagefind index.
# Generated sites carry a copy as build.sh; deployment pipelines can call this
# script directly with the site directory as the first argument.
# Usage: sh build-site.sh [site-dir [zola-args...]]
set -eu

if [ "$#" -gt 0 ] && [ -d "$1" ]; then
  cd "$1"
  shift
else
  cd "$(dirname "$0")"
fi

zola build "$@"

# Zola only loads feed templates with an .xml extension, while the historical
# /feed.rss URL must keep working. Publish the same document under both names
# for every generated feed: the default language at public/feed.xml, each other
# language at public/<lang>/feed.xml and section feeds up to three levels deep.
# Plain globs keep the generated build.sh dependent on the shell and `cp` only.
for feed in public/feed.xml public/*/feed.xml public/*/*/feed.xml public/*/*/*/feed.xml; do
  if [ -f "$feed" ]; then
    cp -- "$feed" "${feed%.xml}.rss"
  fi
done

# Theme security headers: four variants (strict / pagefind / analytics /
# pagefind.analytics). pagefind.yml selects the Pagefind variant; a non-empty
# analytics_google in zola.toml selects the analytics variant (Google Tag
# Manager + Analytics origins). The first-line marker tells the theme default
# apart from a site's own static/_headers override, and the extra templates are
# never published.
has_analytics=false
if [ -f zola.toml ]; then
  while IFS= read -r line || [ -n "$line" ]; do
    # 去掉行首空白后再判注释/键：缩进的 `# analytics_google = ...` 是注释，
    # 不能被当成启用统计（2026-12-30 审计 B44）。
    line="${line#"${line%%[![:space:]]*}"}"
    case "$line" in
      \#*) ;;
      analytics_google[[:space:]]=*)
        value="${line#*=}"
        value="${value%%#*}"
        value="${value#"${value%%[![:space:]]*}"}"
        value="${value%"${value##*[![:space:]]}"}"
        case "$value" in
          "" | '""' | "''") ;;
          *) has_analytics=true ;;
        esac
        ;;
    esac
  done < zola.toml
fi
header_variant=""
if [ -f pagefind.yml ]; then
  if [ "$has_analytics" = "true" ]; then
    header_variant="_headers.pagefind.analytics"
  else
    header_variant="_headers.pagefind"
  fi
elif [ "$has_analytics" = "true" ]; then
  header_variant="_headers.analytics"
fi
if [ -n "$header_variant" ] && [ -f "public/$header_variant" ]; then
  if [ -f public/_headers ]; then
    first_header_line=""
    IFS= read -r first_header_line < public/_headers || true
    case "$first_header_line" in
      "# zola-vitepress-theme default headers"*) cp -- "public/$header_variant" public/_headers ;;
    esac
  fi
fi
rm -f -- public/_headers.pagefind public/_headers.analytics public/_headers.pagefind.analytics

if [ -f pagefind.yml ]; then
  # Chinese, Japanese and Thai need pagefind_extended: the standard build
  # does not segment unspaced text, so a Chinese paragraph becomes one token.
  if command -v pagefind_extended >/dev/null 2>&1; then
    pagefind_extended --site public
  elif command -v pagefind >/dev/null 2>&1; then
    echo "warning: pagefind_extended not found; the standard pagefind does not segment Chinese, Japanese or Thai. Install the extended build from https://github.com/Pagefind/pagefind/releases" >&2
    pagefind --site public
  else
    echo "pagefind_extended not found: install the extended standalone binary from https://github.com/Pagefind/pagefind/releases" >&2
    exit 1
  fi
fi
