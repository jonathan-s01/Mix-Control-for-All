#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception
#
# Builds the Rust core for iPad and the iPad simulator, generates the Swift bindings, and
# packages apple/Frameworks/SwitchboardCore.xcframework. Run on a Mac from the repository
# root: tools/build-apple-core.sh [debug|release]
#
# Needs: rustup targets aarch64-apple-ios and aarch64-apple-ios-sim, and Xcode. If
# xcode-select points at the Command Line Tools, this script uses Xcode.app anyway.

set -euo pipefail
cd "$(dirname "$0")/.."
PROFILE="${1:-release}"
if [ "$PROFILE" = "release" ]; then FLAG="--release"; else FLAG=""; fi
export DEVELOPER_DIR="${DEVELOPER_DIR:-/Applications/Xcode.app/Contents/Developer}"
export IPHONEOS_DEPLOYMENT_TARGET="${IPHONEOS_DEPLOYMENT_TARGET:-17.0}"

echo "Building the core for iPad."
cargo build -p sb-ffi --lib $FLAG --target aarch64-apple-ios
echo "Building the core for the iPad simulator."
cargo build -p sb-ffi --lib $FLAG --target aarch64-apple-ios-sim
echo "Building the core for this Mac, to read its interface."
cargo build -p sb-ffi --lib $FLAG

OUT=apple/Generated
rm -rf "$OUT" && mkdir -p "$OUT"
echo "Generating Swift bindings."
cargo run -q -p sb-ffi --features bindgen --bin uniffi-bindgen -- \
  generate --library "target/$PROFILE/libsb_ffi.dylib" --language swift --out-dir "$OUT"

HEADERS="$(mktemp -d)"
cp "$OUT/sb_ffiFFI.h" "$HEADERS/"
cp "$OUT/sb_ffiFFI.modulemap" "$HEADERS/module.modulemap"

FW=apple/Frameworks/SwitchboardCore.xcframework
rm -rf "$FW" && mkdir -p apple/Frameworks
echo "Packaging $FW."
xcodebuild -create-xcframework \
  -library "target/aarch64-apple-ios/$PROFILE/libsb_ffi.a" -headers "$HEADERS" \
  -library "target/aarch64-apple-ios-sim/$PROFILE/libsb_ffi.a" -headers "$HEADERS" \
  -output "$FW" >/dev/null
rm -rf "$HEADERS"
echo "Done. Next: cd apple && xcodegen generate"
