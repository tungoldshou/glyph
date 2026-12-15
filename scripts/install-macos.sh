#!/usr/bin/env bash
# Build Glyph for macOS and install into /Applications.
# Usage: ./scripts/install-macos.sh   (or:  npm run install:mac)

set -euo pipefail

cd "$(dirname "$0")/.."

APP_NAME="Glyph"
APP_BUNDLE="$APP_NAME.app"
INSTALL_DIR="/Applications"
BUNDLE_OUT="src-tauri/target/release/bundle/macos/$APP_BUNDLE"

GREEN='\033[0;32m'; YELLOW='\033[1;33m'; RED='\033[0;31m'; NC='\033[0m'
info()  { printf "${GREEN}==>${NC} %s\n" "$*"; }
warn()  { printf "${YELLOW}!! ${NC} %s\n" "$*"; }
fail()  { printf "${RED}xx ${NC} %s\n" "$*" >&2; exit 1; }

# Detect arch — silicon / intel
ARCH=$(uname -m)
info "Building $APP_NAME for macOS ($ARCH)"

# Stop any running instance so /Applications copy isn't blocked
if pgrep -xq "$APP_NAME"; then
    warn "$APP_NAME is running — killing it"
    pkill -x "$APP_NAME" || true
    sleep 1
fi

# Build
info "Running 'npm run tauri build -- --bundles app' (first run can take several minutes)"
npm run tauri build -- --bundles app

# Sanity check
[[ -d "$BUNDLE_OUT" ]] || fail "Build finished but $BUNDLE_OUT not found"

# Replace installed copy
if [[ -d "$INSTALL_DIR/$APP_BUNDLE" ]]; then
    info "Removing existing $INSTALL_DIR/$APP_BUNDLE"
    rm -rf "$INSTALL_DIR/$APP_BUNDLE"
fi

info "Copying to $INSTALL_DIR/"
cp -R "$BUNDLE_OUT" "$INSTALL_DIR/"

# Strip the macOS quarantine attribute so it opens without "unidentified developer" prompt
xattr -dr com.apple.quarantine "$INSTALL_DIR/$APP_BUNDLE" 2>/dev/null || true

info "Installed: $INSTALL_DIR/$APP_BUNDLE"
info "Launch with: open '$INSTALL_DIR/$APP_BUNDLE'"

# Offer to launch
read -p "$(printf "${YELLOW}>>${NC} Open Glyph now? [Y/n] ")" -n 1 -r REPLY
echo
if [[ ! $REPLY =~ ^[Nn]$ ]]; then
    open "$INSTALL_DIR/$APP_BUNDLE"
fi
