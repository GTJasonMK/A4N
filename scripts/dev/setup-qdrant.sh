#!/usr/bin/env bash
# 下载已固定版本和哈希的官方 Qdrant 程序。
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=scripts/lib/common.sh
source "$SCRIPT_DIR/../lib/common.sh"
DEST="$PROJECT_ROOT/tools/qdrant"
TARGET=""
OUTPUT=""
RELEASE=false

while [[ $# -gt 0 ]]; do
    case "$1" in
        --target)
            [[ -n "${2:-}" ]] || die "--target 缺少目标平台"
            TARGET="$2"
            shift 2
            ;;
        --output)
            [[ -n "${2:-}" ]] || die "--output 缺少输出路径"
            OUTPUT="$2"
            shift 2
            ;;
        --release)
            RELEASE=true
            shift
            ;;
        *) die "未知参数: $1" ;;
    esac
done

if [[ -z "$TARGET" ]]; then
    TARGET="$(uname -s)-$(uname -m)"
fi
case "$TARGET" in
  Linux-x86_64|Linux-amd64|linux-x86_64|x86_64-unknown-linux-gnu)
    PLATFORM="linux-x86_64"
    ;;
  Linux-aarch64|Linux-arm64|linux-aarch64|aarch64-unknown-linux-*)
    PLATFORM="linux-aarch64"
    ;;
  Darwin-x86_64|macos-x86_64|x86_64-apple-darwin)
    PLATFORM="macos-x86_64"
    ;;
  Darwin-arm64|macos-aarch64|aarch64-apple-darwin)
    PLATFORM="macos-aarch64"
    ;;
  MINGW*-x86_64|MSYS*-x86_64|windows-x86_64|x86_64-pc-windows-msvc)
    PLATFORM="windows-x86_64"
    ;;
  *) die "不支持的 Qdrant 平台: $TARGET" ;;
esac
NAME=qdrant
[[ "$PLATFORM" != windows-* ]] || NAME=qdrant.exe
OUTPUT="${OUTPUT:-$DEST/bin/$NAME}"

IFS=$'\t' read -r VERSION ASSET ARCHIVE_SHA256 <<<"$(qdrant_release_metadata "$PLATFORM")"
URL="https://github.com/qdrant/qdrant/releases/download/${VERSION}/${ASSET}"
mkdir -p "$(dirname "$OUTPUT")"
TMP="$(make_target_temp_dir qdrant-setup)"
trap 'rm -rf "$TMP"' EXIT
ARCHIVE="$TMP/$ASSET"
echo "→ 下载 $URL"
curl -fsSL --retry 3 --retry-delay 2 -o "$ARCHIVE" "$URL"
actual_sha256="$(sha256_file "$ARCHIVE")"
[[ "$actual_sha256" == "$ARCHIVE_SHA256" ]] \
  || die "Qdrant 安装包校验失败：得到 $actual_sha256，预期 $ARCHIVE_SHA256"
PYTHON=python3
command -v "$PYTHON" >/dev/null || PYTHON=python
"$PYTHON" - "$ARCHIVE" "$NAME" "$TMP/$NAME" <<'PY'
import shutil
import sys
import tarfile
import zipfile
from pathlib import Path, PurePosixPath

archive, binary, output = Path(sys.argv[1]), sys.argv[2], Path(sys.argv[3])
if archive.suffix == ".zip":
    with zipfile.ZipFile(archive) as bundle:
        entry, = (member for member in bundle.infolist()
                  if not member.is_dir() and PurePosixPath(member.filename).name == binary)
        with bundle.open(entry) as source, output.open("xb") as destination:
            shutil.copyfileobj(source, destination)
else:
    with tarfile.open(archive) as bundle:
        entry, = (member for member in bundle
                  if member.isfile() and PurePosixPath(member.name).name == binary)
        with bundle.extractfile(entry) as source, output.open("xb") as destination:
            shutil.copyfileobj(source, destination)
PY
if $RELEASE && [[ "$PLATFORM" == linux-* ]]; then
    require_command strip
    strip --strip-unneeded "$TMP/$NAME"
fi
install -m 755 "$TMP/$NAME" "$OUTPUT"
echo "✓ 已安装: $OUTPUT ($VERSION)"
