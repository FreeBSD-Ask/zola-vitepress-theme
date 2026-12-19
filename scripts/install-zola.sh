#!/usr/bin/env bash
# Install Zola 0.23.6 (musl static build) into .local/bin.
# Used by deployment pipelines (for example Vercel's Install Command).
# INSTALL_DIR overrides the destination; the default is .local/bin at the
# repository root. Verified against the release asset's sha256 before use.
set -euo pipefail

script_dir="$(CDPATH= cd -- "$(dirname "$0")" && pwd)"
repo_root="$(CDPATH= cd -- "$script_dir/.." && pwd)"

case "$(uname -s)-$(uname -m)" in
  Linux-x86_64) ;;
  *)
    echo "unsupported platform for the pinned Zola asset: $(uname -s) $(uname -m)" >&2
    echo "install Zola manually: https://github.com/getzola/zola/releases" >&2
    exit 1
    ;;
esac

install_dir="${INSTALL_DIR:-$repo_root/.local/bin}"
mkdir -p "$install_dir"
install_dir="$(CDPATH= cd -- "$install_dir" && pwd)"

version="0.23.6"
# 校验和来自 GitHub Releases 资产的 digest（sha256），版本升级时同步更新。
sha256="7d77a4220a4f699cba2fc0e0c7859f780e887e269159ad4fab90e11ea16c906f"
url="https://github.com/getzola/zola/releases/download/v${version}/zola-v${version}-x86_64-unknown-linux-musl.tar.gz"

binary="$install_dir/zola"
if [ -x "$binary" ] && "$binary" --version 2>&1 | grep -q "$version"; then
  exit 0
fi

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

curl -fsSL --connect-timeout 15 --max-time 300 --retry 3 --retry-delay 5 \
  -o "$tmp/zola.tar.gz" "$url"

echo "${sha256}  $tmp/zola.tar.gz" | sha256sum -c -
tar -xzf "$tmp/zola.tar.gz" -C "$install_dir"

if ! "$binary" --version 2>&1 | grep -q "$version"; then
  echo "zola ${version} install failed" >&2
  exit 1
fi
