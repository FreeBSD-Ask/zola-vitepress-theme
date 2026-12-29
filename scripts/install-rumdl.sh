#!/usr/bin/env bash
# 安装 rumdl（Rust 实现的 markdownlint 兼容检查器）到 INSTALL_DIR（默认
# <repo>/.local/bin）。
#
# 为什么不用 npm 的 markdownlint-cli2：本仓库已冻结“无 Node 工具链”契约
# （docs/contracts/no-node.md），CI 不得以 node_modules 为前提。rumdl 直接读取
# .markdownlint.json，规则 ID 与 markdownlint 一致。
#
# 版本与摘要取自发布资产的 sha256。资产内容不应随时间变化，
# 校验失败说明下载被篡改或损坏，必须中止而不是继续。
set -euo pipefail

script_dir="$(CDPATH='' cd -- "$(dirname "$0")" && pwd)"
repo_root="$(CDPATH='' cd -- "$script_dir/.." && pwd)"

version="0.4.4"

# 资产按 x86_64 发布；不要把 x86_64 二进制装到 ARM 主机上。
case "$(uname -m)" in
  x86_64 | amd64) ;;
  *)
    echo "unsupported rumdl architecture: $(uname -m) (only x86_64 assets are pinned)" >&2
    echo "install rumdl manually: https://github.com/rvben/rumdl/releases/tag/v${version}" >&2
    exit 1
    ;;
esac

case "$(uname -s)" in
  Linux)
    asset="rumdl-v${version}-x86_64-unknown-linux-gnu.tar.gz"
    sha256="ca0b6e1508e57ff0dfb370ac6567e08a969a8e89354b31ab41bbf3554e68388e"
    ;;
  Darwin)
    asset="rumdl-v${version}-x86_64-apple-darwin.tar.gz"
    sha256="56e8dadf905bc879b30fc38e6efe728409d7bb26b6170622dd9ffb75d0b5e202"
    ;;
  MINGW* | MSYS* | CYGWIN*)
    asset="rumdl-v${version}-x86_64-pc-windows-msvc.zip"
    sha256="30eff563102c7d9012294ca371e7230ffba347dc3f61a389a6ddcee57b31e519"
    ;;
  *)
    echo "unsupported platform: $(uname -s) $(uname -m)" >&2
    echo "install rumdl manually: https://github.com/rvben/rumdl/releases/tag/v${version}" >&2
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

# 命令存在且版本一致时直接返回，避免每次 CI 都重新下载。
if command -v rumdl >/dev/null 2>&1; then
  installed="$(rumdl --version 2>&1 | awk '{print $2}' || true)"
  if [ "$installed" = "$version" ]; then
    exit 0
  fi
fi

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

curl -fsSL \
  --proto '=https' --proto-redir '=https' \
  --connect-timeout 15 \
  --max-time 180 \
  --retry 3 \
  --retry-delay 5 \
  --retry-connrefused \
  "https://github.com/rvben/rumdl/releases/download/v${version}/${asset}" \
  -o "$tmp/$asset"

# 先校验再解压。macOS 自带 shasum 而不一定有 sha256sum。
if command -v sha256sum >/dev/null 2>&1; then
  echo "${sha256}  $tmp/$asset" | sha256sum -c -
else
  echo "${sha256}  $tmp/$asset" | shasum -a 256 -c -
fi

case "$asset" in
  *.zip)
    if command -v unzip >/dev/null 2>&1; then
      unzip -o -q "$tmp/$asset" -d "$install_dir"
    elif tar -xf "$tmp/$asset" -C "$install_dir" 2>/dev/null; then
      :
    else
      echo "unzip or a zip-capable tar is required to extract the Windows rumdl archive" >&2
      exit 1
    fi
    ;;
  *) tar -xzf "$tmp/$asset" -C "$install_dir" ;;
esac

binary="$install_dir/rumdl"
[ -x "$binary" ] || binary="$install_dir/rumdl.exe"
installed="$("$binary" --version 2>&1 | awk '{print $2}' || true)"
if [ "$installed" != "$version" ]; then
  echo "rumdl ${version} install failed, got: ${installed:-missing}" >&2
  exit 1
fi

if [ -n "${GITHUB_PATH:-}" ] && [ -f "$GITHUB_PATH" ]; then
  grep -qxF "$install_dir" "$GITHUB_PATH" 2>/dev/null || echo "$install_dir" >> "$GITHUB_PATH"
fi

echo "rumdl ${version} installed to ${install_dir}"
