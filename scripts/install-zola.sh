#!/usr/bin/env bash
# Install a pinned Zola release into INSTALL_DIR (default: <repo>/.local/bin).
# Used by deployment pipelines and by local checkouts.
# The release asset is verified against its publish digest (sha256) before use.
set -euo pipefail

script_dir="$(CDPATH='' cd -- "$(dirname "$0")" && pwd)"
repo_root="$(CDPATH='' cd -- "$script_dir/.." && pwd)"

version="0.23.6"
archive="tar.gz"

case "$(uname -s)-$(uname -m)" in
  Linux-x86_64 | Linux-amd64)
    target="x86_64-unknown-linux-musl"
    sha256="7d77a4220a4f699cba2fc0e0c7859f780e887e269159ad4fab90e11ea16c906f"
    ;;
  Linux-aarch64 | Linux-arm64)
    target="aarch64-unknown-linux-gnu"
    sha256="266448fffbf7c7004ca399d0e76dd699541771096d8a42aede98cebe2a029d02"
    ;;
  Darwin-arm64 | Darwin-aarch64)
    target="aarch64-apple-darwin"
    sha256="cbffbd29b3f59c3f52633507c8cb945a7a02d8b1399b43b235f5932912297aa3"
    ;;
  Darwin-x86_64)
    target="x86_64-apple-darwin"
    sha256="79a4d0ab51a4d863c068e6e594c6fce36f0aa17429a414ea63066f5910d14460"
    ;;
  MINGW* | MSYS* | CYGWIN*)
    if [ "$(uname -m)" != "x86_64" ]; then
      echo "unsupported Windows architecture: $(uname -m)" >&2
      echo "install Zola manually: https://github.com/getzola/zola/releases" >&2
      exit 1
    fi
    target="x86_64-pc-windows-msvc"
    sha256="79179284f816febc281adbedb27189806cf22f83e8be4d0fca6835fbeeb09587"
    archive="zip"
    ;;
  *)
    echo "unsupported platform for the pinned Zola asset: $(uname -s) $(uname -m)" >&2
    echo "install Zola manually: https://github.com/getzola/zola/releases" >&2
    exit 1
    ;;
esac

install_dir="${INSTALL_DIR:-$repo_root/.local/bin}"
case "$install_dir" in
  /* | [A-Za-z]:[/\\]*) ;;
  *) install_dir="$PWD/$install_dir" ;;
esac
mkdir -p "$install_dir"
install_dir="$(CDPATH='' cd -- "$install_dir" && pwd)"

url="https://github.com/getzola/zola/releases/download/v${version}/zola-v${version}-${target}.${archive}"
binary="$install_dir/zola"
[ "$archive" = "zip" ] && binary="$binary.exe"

add_to_path() {
  if [ -n "${GITHUB_PATH:-}" ] && [ -f "$GITHUB_PATH" ]; then
    grep -qxF "$install_dir" "$GITHUB_PATH" 2>/dev/null || echo "$install_dir" >> "$GITHUB_PATH"
  fi
}

# Capture the version before matching: with `set -o pipefail`, `cmd | grep -q`
# is subject to a race where grep exits early and flips the pipeline status.
check_version() {
  case "$("$binary" --version 2>&1 || true)" in
    *"zola $version"*) return 0 ;;
    *) return 1 ;;
  esac
}

# Reuse an already-correct binary, but still check its version.
if [ -x "$binary" ] && check_version; then
  add_to_path
  exit 0
fi

tmp="$(mktemp -d)"
cleanup() {
  # `mktemp -d` returns an absolute path; never delete a shallow path.
  case "$tmp" in
    /?*) [ "$tmp" != "/" ] && rm -rf -- "$tmp" ;;
  esac
}
trap cleanup EXIT INT TERM

curl -fsSL --proto '=https' --proto-redir '=https' \
  --connect-timeout 15 --max-time 300 --retry 3 --retry-delay 5 \
  -o "$tmp/zola.${archive}" "$url"

# Verify before extracting. macOS ships `shasum`, not `sha256sum`.
if command -v sha256sum >/dev/null 2>&1; then
  echo "${sha256}  $tmp/zola.${archive}" | sha256sum -c -
else
  echo "${sha256}  $tmp/zola.${archive}" | shasum -a 256 -c -
fi

mkdir -p "$tmp/unpacked"
if [ "$archive" = "zip" ]; then
  # Git Bash ships GNU tar (no zip support) and often lacks unzip, so try
  # unzip, then PowerShell Expand-Archive (built into Windows), then Windows'
  # bundled bsdtar explicitly instead of relying on PATH order.
  extracted=false
  if command -v unzip >/dev/null 2>&1; then
    if unzip -q -o "$tmp/zola.zip" -d "$tmp/unpacked"; then extracted=true; fi
  fi
  if [ "$extracted" != "true" ] && command -v powershell.exe >/dev/null 2>&1; then
    wfile="$tmp/zola.zip"; wdest="$tmp/unpacked"
    if command -v cygpath >/dev/null 2>&1; then
      wfile="$(cygpath -w "$tmp/zola.zip")"; wdest="$(cygpath -w "$tmp/unpacked")"
    fi
    if powershell.exe -NoProfile -NonInteractive -Command "Expand-Archive -LiteralPath '$wfile' -DestinationPath '$wdest' -Force" >/dev/null 2>&1; then
      extracted=true
    fi
  fi
  if [ "$extracted" != "true" ] && [ -x /c/Windows/System32/tar.exe ]; then
    if /c/Windows/System32/tar.exe -xf "$(cygpath -w "$tmp/zola.zip" 2>/dev/null || echo "$tmp/zola.zip")" -C "$(cygpath -w "$tmp/unpacked" 2>/dev/null || echo "$tmp/unpacked")"; then
      extracted=true
    fi
  fi
  if [ "$extracted" != "true" ]; then
    echo "cannot extract the Windows Zola archive: install unzip or use PowerShell Expand-Archive" >&2
    exit 1
  fi
else
  tar -xzf "$tmp/zola.tar.gz" -C "$tmp/unpacked"
fi
found="$(find "$tmp/unpacked" -type f \( -name zola -o -name zola.exe \) | head -n 1)"
if [ -z "$found" ]; then
  echo "zola ${version} archive did not contain the binary" >&2
  exit 1
fi
install -m 0755 "$found" "$binary" 2>/dev/null || cp "$found" "$binary"

if ! check_version; then
  echo "zola ${version} install failed" >&2
  exit 1
fi

add_to_path
echo "zola ${version} installed to ${install_dir}"
