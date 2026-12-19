#!/usr/bin/env bash
# 安装 Pagefind 独立二进制（扩展版）到仓库根的 .local/bin。
#
# 为什么用扩展版：标准版只在空格处分词，整段汉字会被索引成一个巨型词，
# 中文站点的搜索会召回大量整页。扩展版带 jieba 分词，中文、日文与泰文
# 才能切分。npm 的 `npx pagefind` 默认就是扩展版，但仓库不再依赖 Node，
# 因此这里直接下载官方发布的独立二进制。
#
# 版本与摘要取自发布资产的 digest（sha256）。资产内容不应随时间变化，
# 校验失败说明下载被篡改或损坏，必须中止而不是继续构建。
set -euo pipefail

cd "$(dirname "$0")/.."

install_dir="${INSTALL_DIR:-$PWD/.local/bin}"
case "$install_dir" in
  /* | [A-Za-z]:[/\\]*) ;;
  *) install_dir="$PWD/$install_dir" ;;
esac
mkdir -p "$install_dir"
install_dir="$(CDPATH= cd -- "$install_dir" && pwd)"

version="1.6.0"
prefix="pagefind_extended-v${version}"

case "$(uname -s)" in
  Linux)
    asset="${prefix}-x86_64-unknown-linux-musl.tar.gz"
    sha256="20a992fd64af2ee4fbf39b99245a1135303b6813f79af7ac72a5e27247919b07"
    ;;
  Darwin)
    asset="${prefix}-x86_64-apple-darwin.tar.gz"
    sha256="9bc236d1551fe7fcd6f89eee37320246c2105bb3b8eb5aff58cf2e448b001056"
    ;;
  MINGW* | MSYS* | CYGWIN*)
    asset="${prefix}-x86_64-pc-windows-msvc.tar.gz"
    sha256="e7abb1f50f89a2c96913bb18400d1fbcb2bbd7933d2589642fe6b5506ac5471b"
    ;;
  *)
    echo "unsupported platform: $(uname -s) $(uname -m)" >&2
    echo "install pagefind manually: https://github.com/Pagefind/pagefind/releases/tag/v${version}" >&2
    exit 1
    ;;
esac

# 命令存在且版本一致时直接返回，避免每次 CI 都重新下载。
if command -v pagefind_extended >/dev/null 2>&1; then
  installed="$(pagefind_extended --version 2>&1 | awk '{print $2}' || true)"
  if [ "$installed" = "$version" ]; then
    exit 0
  fi
fi

curl_args=(
  -fsSL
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

# 先校验再解压。
echo "${sha256}  $tmp/pagefind.tar.gz" | sha256sum -c -

tar -xzf "$tmp/pagefind.tar.gz" -C "$install_dir"

# 生成站点的 build.sh 与本地命令都调用 `pagefind`，这里把扩展版同时挂到
# 这个名字下，避免旧脚本在 PATH 中回落到标准版而丢掉中文分词。
if [ -x "$install_dir/pagefind_extended" ]; then
  ln -sf pagefind_extended "$install_dir/pagefind"
elif [ -f "$install_dir/pagefind_extended.exe" ]; then
  cp "$install_dir/pagefind_extended.exe" "$install_dir/pagefind.exe"
fi

# The install directory is not on PATH yet, so call the binary by path.
binary="$install_dir/pagefind_extended"
[ -x "$binary" ] || binary="$install_dir/pagefind_extended.exe"
installed="$("$binary" --version 2>&1 | awk '{print $2}' || true)"
if [ "$installed" != "$version" ]; then
  echo "pagefind_extended ${version} install failed, got: ${installed:-missing}" >&2
  exit 1
fi

if [ -n "${GITHUB_PATH:-}" ]; then
  echo "$install_dir" >> "$GITHUB_PATH"
fi

echo "pagefind_extended ${version} installed to ${install_dir}"
