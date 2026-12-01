#!/usr/bin/env bash
set -euo pipefail

echo "=== Building RUSUM FONTS for macOS (Universal Apple Silicon + Intel) ==="
rustup target add aarch64-apple-darwin x86_64-apple-darwin
npm install
if [ -f "src-tauri/icons/icon.png" ]; then
  npx @tauri-apps/cli icon src-tauri/icons/icon.png
fi
npx tauri build --target universal-apple-darwin
echo "=== DONE! Find your .DMG in: src-tauri/target/universal-apple-darwin/release/bundle/dmg/ ==="
