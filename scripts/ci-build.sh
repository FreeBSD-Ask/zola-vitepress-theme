#!/usr/bin/env bash
# Build a GitBook site with this theme from CI (single book or multi-doc).
#
# The inputs are environment variables so both the root action and the
# reusable workflow's composite actions share one implementation:
#   THEME_PATH, BUILD_MODE (book|multidoc), SOURCE, SUMMARY, OUTPUT,
#   BASE_URL, PRESET, SITE_ASSETS, LANGUAGE, CONFIG, SOURCES, SITE_CONFIG
# Outputs (when GITHUB_OUTPUT is set): site (public dir), output (site root).
set -euo pipefail

mode="${BUILD_MODE:-book}"
theme="${THEME_PATH:-$(cd "$(dirname "$0")/.." && pwd)}"
theme="$(CDPATH='' cd -- "$theme" && pwd)"
case "$theme" in
  *"'"*) echo "theme path must not contain a single quote" >&2; exit 1 ;;
esac

runner_tmp="${RUNNER_TEMP:-$(mktemp -d)}"
bin="$runner_tmp/zvt-bin"
mkdir -p "$bin"

INSTALL_DIR="$bin" bash "$theme/scripts/install-zola.sh"
INSTALL_DIR="$bin" bash "$theme/scripts/install-pagefind.sh"

# Prefer building the converter from the checked-out theme source when a Rust
# toolchain is available: the downloaded release asset can lag behind the
# theme commit (C24), and the converter's output must match the theme and
# workflow that are actually pinned. Consumers without Rust (the composite
# Action promises "no Rust needed") still fall back to the pinned release.
build_converter_from_source() {
  cargo build --release --locked \
    --manifest-path "$theme/tools/Cargo.toml" \
    --target-dir "$theme/tools/target" \
    -p gitbook2zola
  if [ -f "$theme/tools/target/release/gitbook2zola.exe" ]; then
    cp "$theme/tools/target/release/gitbook2zola.exe" "$bin/gitbook2zola.exe"
  else
    cp "$theme/tools/target/release/gitbook2zola" "$bin/gitbook2zola"
    chmod +x "$bin/gitbook2zola"
  fi
}

converter_built=false
if [ -f "$theme/tools/Cargo.toml" ] && command -v cargo >/dev/null 2>&1; then
  echo "building gitbook2zola from theme source at $theme" >&2
  build_converter_from_source
  converter_built=true
fi
if [ "$converter_built" != "true" ]; then
  if ! INSTALL_DIR="$bin" bash "$theme/scripts/install-gitbook2zola.sh"; then
    if [ -f "$theme/tools/Cargo.toml" ] && command -v cargo >/dev/null 2>&1; then
      echo "release asset unavailable, building the converter from source" >&2
      build_converter_from_source
    else
      echo "converter install failed (no usable release asset or extraction tool) and no Rust toolchain is available to build it" >&2
      exit 1
    fi
  fi
fi
export PATH="$bin:$PATH"
if [ -n "${GITHUB_PATH:-}" ] && [ -f "$GITHUB_PATH" ]; then
  grep -qxF "$bin" "$GITHUB_PATH" 2>/dev/null || echo "$bin" >> "$GITHUB_PATH"
fi

# The converter refuses an output directory that overlaps --source. A book
# checked out at the workspace root needs a sibling in RUNNER_TEMP.
output="${OUTPUT:-}"
[ -n "$output" ] || output="$runner_tmp/zola-site"
case "$output" in
  /* | [A-Za-z]:[/\\]*) ;;
  *) output="$PWD/$output" ;;
esac
mkdir -p "$(dirname "$output")"

if [ "$mode" = "multidoc" ]; then
  if [ -z "${BASE_URL:-}" ]; then
    echo "multidoc mode requires BASE_URL" >&2
    exit 1
  fi
  if [ "${GITHUB_ACTIONS:-}" = "true" ] && [ "$(uname -s 2>/dev/null || echo unknown)" = "Linux" ]; then
    # GitHub-hosted runners already carry zram swap; third-party swap actions
    # delete /dev/zram0 and fail with "No space left on device".
    if [ -z "$(swapon --show=NAME --noheadings 2>/dev/null || true)" ]; then
      sudo fallocate -l 16G /swapfile
      sudo chmod 600 /swapfile
      sudo mkswap /swapfile
      sudo swapon /swapfile
    fi
  fi
  args=(build --config "${CONFIG:-docs.json}" --sources "${SOURCES:-sources}"
        --output "$output" --base-url "$BASE_URL" --theme-path "$theme" --force)
  [ -n "${SITE_CONFIG:-}" ] && args+=(--site-config "$SITE_CONFIG")
  [ -n "${SITE_ASSETS:-}" ] && args+=(--site-assets "$SITE_ASSETS")
  gitbook2zola "${args[@]}"
else
  args=(build --source "${SOURCE:-.}" --summary "${SUMMARY:-SUMMARY.md}"
        --output "$output" --theme-path "$theme" --force)
  [ -n "${BASE_URL:-}" ] && args+=(--base-url "$BASE_URL")
  [ -n "${LANGUAGE:-}" ] && args+=(--lang "$LANGUAGE")
  [ -n "${PRESET:-}" ] && args+=(--preset "$PRESET")
  [ -n "${SITE_ASSETS:-}" ] && args+=(--site-assets "$SITE_ASSETS")
  gitbook2zola "${args[@]}"
fi

# 生成站点的 build.sh 必须与当前主题的 build-site.sh 逐字一致。发布版
# 转换器内嵌的是构建该发布时的旧副本，这里直接用主题检出里的当前脚本覆盖，
# 避免 `_headers` 变体选择/清理等后置修复在消费方缺失（C24）。
if [ -d "$output" ] && [ -f "$theme/scripts/build-site.sh" ]; then
  cp -- "$theme/scripts/build-site.sh" "$output/build.sh"
  chmod +x "$output/build.sh" 2>/dev/null || true
fi

(
  cd "$output"
  zola check --skip-external-links
)
sh "$output/build.sh"

public="$output/public"
if [ -n "${GITHUB_OUTPUT:-}" ]; then
  echo "site=$(CDPATH='' cd -- "$public" && pwd)" >> "$GITHUB_OUTPUT"
  echo "output=$(CDPATH='' cd -- "$output" && pwd)" >> "$GITHUB_OUTPUT"
fi
