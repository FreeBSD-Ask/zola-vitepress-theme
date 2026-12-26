#!/usr/bin/env bash
# Install the standalone Pagefind binary (extended build) into INSTALL_DIR.
#
# Why extended: the standard build only splits words on spaces, so a Chinese,
# Japanese or Thai paragraph becomes one giant token and search returns whole
# pages. The extended build segments those languages. `npx pagefind` is
# extended, but this repository does not depend on Node, so the official
# standalone binary is downloaded here.
#
# Every asset is pinned to its release digest (sha256). A mismatch means the
# download was tampered with or corrupted; the install aborts.
set -euo pipefail

script_dir="$(CDPATH='' cd -- "$(dirname "$0")" && pwd)"
repo_root="$(CDPATH='' cd -- "$script_dir/.." && pwd)"

install_dir="${INSTALL_DIR:-$repo_root/.local/bin}"
case "$install_dir" in
  /* | [A-Za-z]:[/\\]*) ;;
  *) install_dir="$PWD/$install_dir" ;;
esac
mkdir -p "$install_dir"
install_dir="$(CDPATH='' cd -- "$install_dir" && pwd)"

version="1.6.0"
prefix="pagefind_extended-v${version}"
arch="$(uname -m)"

case "$(uname -s)-$arch" in
  Linux-x86_64 | Linux-amd64)
    target="x86_64-unknown-linux-musl"
    sha256="20a992fd64af2ee4fbf39b99245a1135303b6813f79af7ac72a5e27247919b07"
    ;;
  Linux-aarch64 | Linux-arm64)
    target="aarch64-unknown-linux-musl"
    sha256="46bc248d9b9fa361044d90d7adce4e7fb42156da5256c16da3c7ca6fbc15c9eb"
    ;;
  Darwin-arm64 | Darwin-aarch64)
    target="aarch64-apple-darwin"
    sha256="4b4b97af1ae233b53a388f1cb180f341c88f1e5e49b12406d9f2e725e8c4e6f8"
    ;;
  Darwin-x86_64)
    target="x86_64-apple-darwin"
    sha256="9bc236d1551fe7fcd6f89eee37320246c2105bb3b8eb5aff58cf2e448b001056"
    ;;
  MINGW* | MSYS* | CYGWIN*)
    case "$arch" in
      arm64 | aarch64)
        target="aarch64-pc-windows-msvc"
        sha256="d773f560aa259dddbc9bd2f94140d3a283e0a292f6e4bd1f60bd9496bc57f658"
        ;;
      *)
        target="x86_64-pc-windows-msvc"
        sha256="e7abb1f50f89a2c96913bb18400d1fbcb2bbd7933d2589642fe6b5506ac5471b"
        ;;
    esac
    ;;
  FreeBSD-amd64 | FreeBSD-x86_64)
    target="x86_64-unknown-freebsd"
    sha256="c8431fff21158f4f19cb2fe50325e7ac49683b73f109b95301bcf7ad72551d1d"
    ;;
  *)
    echo "unsupported platform: $(uname -s) $(uname -m)" >&2
    echo "install pagefind manually: https://github.com/Pagefind/pagefind/releases/tag/v${version}" >&2
    exit 1
    ;;
esac

add_to_path() {
  if [ -n "${GITHUB_PATH:-}" ] && [ -f "$GITHUB_PATH" ]; then
    grep -qxF "$install_dir" "$GITHUB_PATH" 2>/dev/null || echo "$install_dir" >> "$GITHUB_PATH"
  fi
}

# Generated sites' build.sh and local commands call `pagefind`; alias the
# extended binary to that name so nothing falls back to the standard build.
ensure_alias() {
  if [ -x "$install_dir/pagefind_extended" ]; then
    ln -sf pagefind_extended "$install_dir/pagefind"
  elif [ -f "$install_dir/pagefind_extended.exe" ]; then
    cp "$install_dir/pagefind_extended.exe" "$install_dir/pagefind.exe"
  fi
}

# Reuse an already-correct binary in INSTALL_DIR so CI does not re-download on
# every run. A same-named binary elsewhere on PATH is not what was requested.
existing="$install_dir/pagefind_extended"
[ -x "$existing" ] || existing="$install_dir/pagefind_extended.exe"
if [ -x "$existing" ]; then
  installed="$("$existing" --version 2>&1 | awk '{print $2}' || true)"
  if [ "$installed" = "$version" ]; then
    ensure_alias
    add_to_path
    exit 0
  fi
fi

asset="${prefix}-${target}.tar.gz"

curl_args=(
  -fsSL
  --proto '=https'
  --proto-redir '=https'
  --connect-timeout 15
  --max-time 180
  --retry 3
  --retry-delay 5
  --retry-connrefused
)

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

curl "${curl_args[@]}" \
  "https://github.com/Pagefind/pagefind/releases/download/v${version}/${asset}" \
  -o "$tmp/pagefind.tar.gz"

# Verify before extracting. macOS ships `shasum`, not `sha256sum`.
if command -v sha256sum >/dev/null 2>&1; then
  echo "${sha256}  $tmp/pagefind.tar.gz" | sha256sum -c -
else
  echo "${sha256}  $tmp/pagefind.tar.gz" | shasum -a 256 -c -
fi

tar -xzf "$tmp/pagefind.tar.gz" -C "$install_dir"
ensure_alias

binary="$install_dir/pagefind_extended"
[ -x "$binary" ] || binary="$install_dir/pagefind_extended.exe"
installed="$("$binary" --version 2>&1 | awk '{print $2}' || true)"
if [ "$installed" != "$version" ]; then
  echo "pagefind_extended ${version} install failed, got: ${installed:-missing}" >&2
  exit 1
fi

add_to_path
echo "pagefind_extended ${version} installed to ${install_dir}"
