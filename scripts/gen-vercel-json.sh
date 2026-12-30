#!/usr/bin/env bash
# Generate a Vercel vercel.json for a theme-built static site.
#
# Single source of truth: the security headers and CSP come from the theme's
# static/_headers.pagefind.analytics variant (the most permissive theme
# variant; Vercel serves every theme feature from one file), so the Cloudflare
# `_headers` files and Vercel cannot drift. The commands delegate to the small
# vercel-install.sh / vercel-build.sh shims copied next to this file on the
# deploy branch; those resolve the theme folder from <site>/zola.toml, so no
# theme directory name is hardcoded here.
#
# Usage:
#   scripts/gen-vercel-json.sh [--theme-root DIR] [--site-dir demo]
#                              [--redirects FILE] [--out FILE]
# Without --out the JSON is written to stdout. --redirects embeds a JSON array
# file verbatim as the top-level "redirects" list (default []).
set -euo pipefail

script_dir="$(CDPATH='' cd -- "$(dirname "$0")" && pwd)"
theme_root="$(CDPATH='' cd -- "$script_dir/.." && pwd)"
site_dir="demo"
redirects_file=""
out=""

while [ "$#" -gt 0 ]; do
  case "$1" in
    --theme-root) theme_root="$2"; shift 2 ;;
    --site-dir) site_dir="$2"; shift 2 ;;
    --redirects) redirects_file="$2"; shift 2 ;;
    --out) out="$2"; shift 2 ;;
    -h | --help)
      sed -n '2,16p' "$0"
      exit 0
      ;;
    *)
      echo "unknown argument: $1" >&2
      exit 2
      ;;
  esac
done

headers_src="$theme_root/static/_headers.pagefind.analytics"
if [ ! -f "$headers_src" ]; then
  echo "gen-vercel-json: missing $headers_src" >&2
  exit 1
fi

header_value() {
  # Only the root `/*` block of the _headers file feeds vercel.json: a header
  # with the same name under another path block must not leak into the
  # site-wide Vercel rule.
  awk -v name="$1" '
    /^[^[:space:]#]/ { in_root = ($0 == "/*"); next }
    in_root && $0 ~ "^[[:space:]]*" name ":" {
      sub("^[[:space:]]*" name ":[[:space:]]*", ""); sub(/\r$/, ""); print; exit
    }
  ' "$headers_src"
}
json_escape() {
  printf '%s' "$1" | sed 's/\\/\\\\/g; s/"/\\"/g'
}

hsts="$(json_escape "$(header_value 'Strict-Transport-Security')")"
xcto="$(json_escape "$(header_value 'X-Content-Type-Options')")"
xfo="$(json_escape "$(header_value 'X-Frame-Options')")"
referrer="$(json_escape "$(header_value 'Referrer-Policy')")"
permissions="$(json_escape "$(header_value 'Permissions-Policy')")"
csp="$(json_escape "$(header_value 'Content-Security-Policy')")"
for pair in "hsts:$hsts" "xcto:$xcto" "xfo:$xfo" "referrer:$referrer" "permissions:$permissions" "csp:$csp"; do
  if [ -z "${pair#*:}" ]; then
    echo "gen-vercel-json: missing required header '${pair%%:*}' in $headers_src" >&2
    exit 1
  fi
done

redirects_json="[]"
if [ -n "$redirects_file" ] && [ -f "$redirects_file" ]; then
  redirects_json="$(cat "$redirects_file")"
  case "$(printf '%s' "$redirects_json" | sed 's/^[[:space:]]*//')" in
    \[*) ;;
    *)
      echo "gen-vercel-json: $redirects_file must contain a JSON array" >&2
      exit 1
      ;;
  esac
fi

if [ "$site_dir" = "demo" ]; then
  install_cmd="bash ./vercel-install.sh"
  build_cmd="bash ./vercel-build.sh"
else
  install_cmd="SITE_DIR=$site_dir bash ./vercel-install.sh"
  build_cmd="SITE_DIR=$site_dir bash ./vercel-build.sh"
fi

json="$(
  cat <<EOF
{
  "\$schema": "https://openapi.vercel.sh/vercel.json",
  "framework": null,
  "installCommand": "$install_cmd",
  "buildCommand": "$build_cmd",
  "outputDirectory": "$site_dir/public",
  "cleanUrls": true,
  "trailingSlash": true,
  "redirects": $redirects_json,
  "headers": [
    {
      "source": "/(.*)",
      "headers": [
        { "key": "Strict-Transport-Security", "value": "$hsts" },
        { "key": "X-Content-Type-Options", "value": "$xcto" },
        { "key": "X-Frame-Options", "value": "$xfo" },
        { "key": "Referrer-Policy", "value": "$referrer" },
        { "key": "Permissions-Policy", "value": "$permissions" },
        { "key": "Content-Security-Policy", "value": "$csp" }
      ]
    },
    {
      "source": "/",
      "headers": [
        { "key": "Cache-Control", "value": "public, max-age=0, s-maxage=600, stale-while-revalidate=86400" }
      ]
    },
    {
      "source": "/(.*)/",
      "headers": [
        { "key": "Cache-Control", "value": "public, max-age=0, s-maxage=600, stale-while-revalidate=86400" }
      ]
    },
    {
      "source": "/pagefind/index/(.*)",
      "headers": [
        { "key": "Cache-Control", "value": "public, max-age=31536000, immutable" }
      ]
    },
    {
      "source": "/pagefind/fragment/(.*)",
      "headers": [
        { "key": "Cache-Control", "value": "public, max-age=31536000, immutable" }
      ]
    },
    {
      "source": "/pagefind/filter/(.*)",
      "headers": [
        { "key": "Cache-Control", "value": "public, max-age=31536000, immutable" }
      ]
    },
    {
      "source": "/pagefind/wasm.(.*)",
      "headers": [
        { "key": "Cache-Control", "value": "public, max-age=604800" }
      ]
    },
    {
      "source": "/pagefind/pagefind-entry.json",
      "headers": [
        { "key": "Cache-Control", "value": "public, max-age=0, must-revalidate" }
      ]
    },
    {
      "source": "/pagefind/pagefind.js",
      "headers": [
        { "key": "Cache-Control", "value": "public, max-age=0, must-revalidate" }
      ]
    },
    {
      "source": "/main.css",
      "has": [{ "type": "query", "key": "h" }],
      "headers": [
        { "key": "Cache-Control", "value": "public, max-age=31536000, immutable" }
      ]
    },
    {
      "source": "/css/(.*)",
      "has": [{ "type": "query", "key": "h" }],
      "headers": [
        { "key": "Cache-Control", "value": "public, max-age=31536000, immutable" }
      ]
    },
    {
      "source": "/js/(.*)",
      "has": [{ "type": "query", "key": "h" }],
      "headers": [
        { "key": "Cache-Control", "value": "public, max-age=31536000, immutable" }
      ]
    },
    {
      "source": "/fonts/(.*)",
      "headers": [
        { "key": "Cache-Control", "value": "public, max-age=2592000" }
      ]
    },
    {
      "source": "/logo.svg",
      "headers": [
        { "key": "Cache-Control", "value": "public, max-age=604800" }
      ]
    },
    {
      "source": "/favicon.ico",
      "headers": [
        { "key": "Cache-Control", "value": "public, max-age=604800" }
      ]
    }
  ]
}
EOF
)"

if [ -n "$out" ]; then
  printf '%s\n' "$json" > "$out"
else
  printf '%s\n' "$json"
fi
