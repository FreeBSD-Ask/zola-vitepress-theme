#!/usr/bin/env bash
# Install the pinned `gitbook2zola` converter from this repository's GitHub
# Release, so a book repository can convert a GitBook checkout without a Rust
# toolchain.
#
# Usage:
#   scripts/install-gitbook2zola.sh
#   INSTALL_DIR=/usr/local/bin scripts/install-gitbook2zola.sh
#   GITBOOK2ZOLA_VERSION=1.0.0 scripts/install-gitbook2zola.sh
#
# Platforms: Linux x86_64/aarch64 (musl), macOS x86_64/aarch64, Windows
# x86_64, FreeBSD x86_64. A missing release asset or unsupported platform
# exits non-zero so the caller can build from source instead.
set -euo pipefail

repo="FreeBSD-Ask/zola-vitepress-theme"

script_dir="$(CDPATH='' cd -- "$(dirname "$0")" && pwd)"
repo_root="$(CDPATH='' cd -- "$script_dir/.." && pwd)"

install_dir="${INSTALL_DIR:-$repo_root/.local/bin}"
case "$install_dir" in
  /* | [A-Za-z]:[/\\]*) ;;
  *) install_dir="$PWD/$install_dir" ;;
esac
mkdir -p "$install_dir"
install_dir="$(CDPATH='' cd -- "$install_dir" && pwd)"

arch="$(uname -m)"
case "$(uname -s)-$arch" in
  Linux-x86_64 | Linux-amd64) target="x86_64-unknown-linux-musl" ;;
  Linux-aarch64 | Linux-arm64) target="aarch64-unknown-linux-musl" ;;
  Darwin-arm64 | Darwin-aarch64) target="aarch64-apple-darwin" ;;
  Darwin-x86_64) target="x86_64-apple-darwin" ;;
  FreeBSD-amd64 | FreeBSD-x86_64) target="x86_64-unknown-freebsd" ;;
  MINGW* | MSYS* | CYGWIN*)
    # Only the x86_64 release asset is published for Windows.
    [ "${arch}" = "x86_64" ] || {
      echo "no Windows ${arch} converter asset; build from source" >&2
      exit 1
    }
    target="x86_64-pc-windows-msvc"
    ;;
  *)
    echo "unsupported platform: $(uname -s) $(uname -m)" >&2
    echo "build from source: cargo build --release --locked --manifest-path tools/Cargo.toml -p gitbook2zola" >&2
    exit 1
    ;;
esac

binary="$install_dir/gitbook2zola"
[ "$target" = "x86_64-pc-windows-msvc" ] && binary="$binary.exe"

curl_args=(
  -fsSL
  --proto '=https'
  --proto-redir '=https'
  --connect-timeout 15
  --max-time 300
  --retry 3
  --retry-delay 5
)

# Version preference: explicit env, then the pin shipped with this source
# tree, then the newest release.
wanted="${GITBOOK2ZOLA_VERSION:-}"
if [ -z "$wanted" ] && [ -f "$repo_root/.gitbook2zola-version" ]; then
  wanted="$(tr -d '[:space:]' < "$repo_root/.gitbook2zola-version")"
fi
if [ -z "$wanted" ]; then
  wanted="$(curl "${curl_args[@]}" "https://api.github.com/repos/${repo}/releases/latest" \
    | sed -n 's/.*"tag_name": "v\([^"]*\)".*/\1/p' | head -n 1)"
fi
if [ -z "$wanted" ]; then
  echo "cannot determine a converter release; set GITBOOK2ZOLA_VERSION" >&2
  exit 1
fi

tmp="$(mktemp -d)"
cleanup() {
  # `mktemp -d` returns an absolute path; never delete a shallow path.
  case "$tmp" in
    /?*) [ "$tmp" != "/" ] && rm -rf -- "$tmp" ;;
  esac
}
trap cleanup EXIT INT TERM

version_of() {
  "$binary" --version 2>/dev/null | awk '{print $2}' || true
}

add_to_path() {
  if [ -n "${GITHUB_PATH:-}" ] && [ -f "$GITHUB_PATH" ]; then
    grep -qxF "$install_dir" "$GITHUB_PATH" 2>/dev/null || echo "$install_dir" >> "$GITHUB_PATH"
  fi
}

download_and_install() {
  version="$1"
  base="https://github.com/${repo}/releases/download/v${version}"
  name="gitbook2zola-${version}-${target}"
  if [ "$target" = "x86_64-pc-windows-msvc" ]; then
    asset="${name}.zip"
  else
    asset="${name}.tar.gz"
  fi
  curl "${curl_args[@]}" -o "$tmp/SHA256SUMS" "$base/SHA256SUMS" 2>/dev/null || return 1
  curl "${curl_args[@]}" -o "$tmp/$asset" "$base/$asset" 2>/dev/null || return 1
  (
    cd "$tmp"
    # The checksum line must exist before verification means anything.
    grep -F " ${asset}" SHA256SUMS > sums || exit 1
    if command -v sha256sum >/dev/null 2>&1; then
      sha256sum -c sums
    else
      shasum -a 256 -c sums
    fi
  ) || return 1
  mkdir -p "$tmp/unpacked"
  if [ "$target" = "x86_64-pc-windows-msvc" ]; then
    # Git Bash ships GNU tar (no zip support) and often lacks unzip; fall back
    # to PowerShell Expand-Archive, then Windows' bundled bsdtar explicitly.
    extracted=false
    if command -v unzip >/dev/null 2>&1; then
      if unzip -q -o "$tmp/$asset" -d "$tmp/unpacked"; then extracted=true; fi
    fi
    if [ "$extracted" != "true" ] && command -v powershell.exe >/dev/null 2>&1; then
      wfile="$tmp/$asset"; wdest="$tmp/unpacked"
      if command -v cygpath >/dev/null 2>&1; then
        wfile="$(cygpath -w "$tmp/$asset")"; wdest="$(cygpath -w "$tmp/unpacked")"
      fi
      if powershell.exe -NoProfile -NonInteractive -Command "Expand-Archive -LiteralPath '$wfile' -DestinationPath '$wdest' -Force" >/dev/null 2>&1; then
        extracted=true
      fi
    fi
    if [ "$extracted" != "true" ] && [ -x /c/Windows/System32/tar.exe ]; then
      if /c/Windows/System32/tar.exe -xf "$(cygpath -w "$tmp/$asset" 2>/dev/null || echo "$tmp/$asset")" -C "$(cygpath -w "$tmp/unpacked" 2>/dev/null || echo "$tmp/unpacked")"; then
        extracted=true
      fi
    fi
    if [ "$extracted" != "true" ]; then
      echo "cannot extract the Windows converter archive: install unzip or use PowerShell Expand-Archive" >&2
      return 1
    fi
  else
    tar -xzf "$tmp/$asset" -C "$tmp/unpacked"
  fi
  found="$(find "$tmp/unpacked" -type f \( -name gitbook2zola -o -name 'gitbook2zola.exe' \) | head -n 1)"
  [ -n "$found" ] || return 1
  install -m 0755 "$found" "$binary" 2>/dev/null || cp "$found" "$binary"
  [ "$(version_of)" = "$version" ] || return 1
  # zola-sep-audit ships alongside the converter since v1.2.0; older release
  # archives do not contain it, and callers decide whether that is fatal.
  audit_found="$(find "$tmp/unpacked" -type f \( -name zola-sep-audit -o -name 'zola-sep-audit.exe' \) | head -n 1)"
  if [ -n "$audit_found" ]; then
    audit_binary="$install_dir/zola-sep-audit"
    [ "$target" = "x86_64-pc-windows-msvc" ] && audit_binary="$audit_binary.exe"
    install -m 0755 "$audit_found" "$audit_binary" 2>/dev/null || cp "$audit_found" "$audit_binary"
  else
    echo "note: release archive ${asset} has no zola-sep-audit (pre-v1.2.0 asset)" >&2
  fi
}

# Reuse an already-correct binary.
if [ -x "$binary" ] && [ "$(version_of)" = "$wanted" ]; then
  add_to_path
  echo "gitbook2zola ${wanted} already installed at ${install_dir}"
  exit 0
fi

if ! download_and_install "$wanted"; then
  echo "no usable gitbook2zola ${wanted} release asset for ${target}" >&2
  echo "release: https://github.com/${repo}/releases/tag/v${wanted}" >&2
  echo "or build from source: cargo build --release --locked --manifest-path tools/Cargo.toml -p gitbook2zola" >&2
  exit 1
fi

add_to_path
echo "gitbook2zola ${wanted} installed to ${install_dir}"
