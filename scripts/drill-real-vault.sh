#!/bin/bash
# Run the vault drill against a COPY of the real vault.
#
# The master password is read with `read -s`: it is not echoed, not written to
# disk, and not passed on a command line (where it would show up in `ps`). It
# only lives in this shell's memory and in the child process's environment.
#
# The real vault is never touched: the test copies it into a scratch dir first.

set -uo pipefail

REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
VAULT="$HOME/Library/Application Support/com.glyph.app/glyph.db"

if [ ! -f "$VAULT" ]; then
    echo "错误：找不到金库文件 $VAULT" >&2
    exit 1
fi

if pgrep -x glyph >/dev/null 2>&1; then
    echo "警告：Glyph 正在运行。请先完全退出 Glyph 再跑这个演练。" >&2
    exit 1
fi

echo "金库: $VAULT"
echo "大小: $(stat -f%z "$VAULT") 字节"
echo "该演练只会操作副本，不会改动上面这个文件。"
echo
printf "请输入主密码（输入时不会显示）: "
IFS= read -r -s PASSWORD
echo
if [ -z "$PASSWORD" ]; then
    echo "密码为空，退出。" >&2
    exit 1
fi

# Export for the child only; nothing is written to disk.
export GLYPH_DRILL_DB="$VAULT"
export GLYPH_DRILL_PASSWORD="$PASSWORD"
# Make a missing vault/password a hard failure instead of a silent skip, so a
# green run can never mean "the drill never actually ran".
export GLYPH_DRILL_REQUIRE=1
unset PASSWORD

cd "$REPO/src-tauri" || exit 1
cargo test --test vault_drill -- --nocapture --test-threads=1
STATUS=$?

unset GLYPH_DRILL_PASSWORD GLYPH_DRILL_REQUIRE
echo
if [ "$STATUS" -eq 0 ]; then
    echo "✅ 演练全部通过"
else
    echo "❌ 演练失败（exit ${STATUS}）—— 不要提交，把上面的输出发我" >&2
fi
exit "$STATUS"
