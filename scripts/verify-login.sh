#!/usr/bin/env bash
#
# Verify that the real vault still logs in with the real master password.
#
# Why a script: the password has to be read without echoing and without ever
# appearing on a command line (where `ps` would expose it to every process on the
# machine). `read -s` into an exported variable is the narrowest way to get it to
# the Rust test.
#
# The test works on a scratch copy of the vault, never on the original, so this
# is safe to run while the app is installed and even while it is running
# (although it is more honest to quit it first — a live vault can be mid-write).
#
#   ./scripts/verify-login.sh
#
set -uo pipefail

REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
VAULT="$HOME/Library/Application Support/com.glyph.app/glyph.db"

if [ ! -f "$VAULT" ]; then
    echo "❌ 找不到金库文件：$VAULT"
    exit 1
fi

if pgrep -x glyph >/dev/null 2>&1; then
    echo "⚠️  Glyph 正在运行。校验用的是副本，不会动到真库，但运行中的库可能正在写。"
    echo "    建议先退出 Glyph（菜单栏 Glyph → 退出，或 ⌘Q）。"
    printf "    仍然继续？[y/N] "
    read -r ANSWER
    case "$ANSWER" in
        y | Y) ;;
        *) echo "已取消。"; exit 1 ;;
    esac
fi

echo "金库：$VAULT"
echo "大小：$(stat -f %z "$VAULT") 字节  修改时间：$(stat -f %Sm "$VAULT")"
echo "SHA256：$(shasum -a 256 "$VAULT" | cut -d' ' -f1)"
echo

printf "请输入主密码（不回显、不落盘、不进命令行）："
read -r -s PASSWORD
printf "\n"
if [ -z "$PASSWORD" ]; then
    echo "❌ 密码为空。"
    exit 1
fi

export GLYPH_CHECK_DB="$VAULT"
export GLYPH_CHECK_PASSWORD="$PASSWORD"
export GLYPH_CHECK_REQUIRE=1

cd "$REPO/src-tauri" || exit 1
cargo test --test login_check -- --ignored --nocapture --test-threads=1
STATUS=$?

unset GLYPH_CHECK_PASSWORD
unset GLYPH_CHECK_DB
unset GLYPH_CHECK_REQUIRE
unset PASSWORD

echo
if [ "$STATUS" -eq 0 ]; then
    echo "✅ 金库可以用这个主密码正常登录，所有条目字段都能解密。"
else
    echo "❌ 校验失败（exit $STATUS）—— 先别做任何写操作，把上面的输出发我。"
    echo "   可用快照/备份：~/Documents/Glyph-Migration-Backup-*/ 或应用备份目录 ~/Library/Application Support/com.glyph.app/backups/"
fi
exit "$STATUS"
