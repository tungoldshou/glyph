#!/usr/bin/env bash
#
# Generate the Ed25519 keypair used to sign Glyph auto-updates.
#
# The private key is written outside the repository (~/.tauri/glyph.key) and is
# never printed to stdout. Only the public key is shown, so it is safe to paste
# into src-tauri/tauri.conf.json.
#
# 生成 Glyph 自动更新用的 Ed25519 签名密钥对。私钥保存在仓库之外，不会打印到终端。

set -euo pipefail

KEY_DIR="$HOME/.tauri"
KEY_PATH="$KEY_DIR/glyph.key"
PUB_PATH="$KEY_PATH.pub"

mkdir -p "$KEY_DIR"
chmod 700 "$KEY_DIR"

FORCE="0"
if [[ -e "$KEY_PATH" ]]; then
    echo "⚠️  Existing updater key found: $KEY_PATH"
    echo "⚠️  已存在更新签名密钥：$KEY_PATH"
    answer=""
    read -r -p "Overwrite it? Previously published updates would no longer verify. [y/N] 是否覆盖？[y/N] " answer || true
    if [[ ! "$answer" =~ ^[Yy]$ ]]; then
        echo "Aborted — the existing key was left untouched."
        echo "已取消——保留现有密钥。"
        exit 0
    fi
    FORCE="1"
fi

echo ""
echo "→ Generating Ed25519 keypair (you will be asked to set a passphrase)."
echo "→ 正在生成 Ed25519 密钥对（接下来会要求设置口令）。"
echo ""

if [[ "$FORCE" == "1" ]]; then
    npx tauri signer generate -w "$KEY_PATH" --force
else
    npx tauri signer generate -w "$KEY_PATH"
fi

# The private key must stay readable by the current user only.
chmod 600 "$KEY_PATH"

echo ""
echo "✅ Keypair written:"
echo "   private: $KEY_PATH (never share or commit this file)"
echo "   public:  $PUB_PATH"
echo ""

if [[ -f "$PUB_PATH" ]]; then
    echo "🔑 Public key / 公钥:"
    echo ""
    cat "$PUB_PATH"
    echo ""
fi

cat <<'EOF'
Next steps / 接下来 3 步：

1) Paste the public key above into src-tauri/tauri.conf.json
   under plugins.updater.pubkey.
   把上面的公钥填入 src-tauri/tauri.conf.json 的 plugins.updater.pubkey。

2) Paste the full contents of ~/.tauri/glyph.key into the GitHub Actions
   secret TAURI_SIGNING_PRIVATE_KEY, and the key passphrase into
   TAURI_SIGNING_PRIVATE_KEY_PASSWORD.
   (Settings → Secrets and variables → Actions.)
   把 ~/.tauri/glyph.key 的全部内容存为 GitHub Secret
   TAURI_SIGNING_PRIVATE_KEY，生成时设置的口令存为
   TAURI_SIGNING_PRIVATE_KEY_PASSWORD。

3) Tag a release and push the tag:
   git tag v0.2.0 && git push --tags
   打标签并推送即可触发发布：
   git tag v0.2.0 && git push --tags

The private key stays on this machine only — never commit it or paste it
into chat. 私钥只保留在本机，切勿提交到仓库或发送到聊天工具。
EOF
