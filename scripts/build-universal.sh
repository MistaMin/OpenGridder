#!/usr/bin/env bash
# Universal (arm64 + x86_64, macOS 11) release binaries in target/universal:
# libog_formats.dylib and og-server.
set -euo pipefail

og_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
source "$og_root/scripts/build-info.sh"
cd "$og_root"
sdk="${AAX_SDK_ROOT:-/Volumes/Developer 2/SDKs/aax-sdk-2-8-1}"

for arch in arm64 x86_64; do
    [ -f "build/deps/$arch/liblilv-static.a" ] || scripts/build-lilv.sh "$arch"
done
if [ -f "$sdk/Interfaces/AAX.h" ]; then
    [ -f build/deps/x86_64/libAAXLibrary_libcpp.a ] || scripts/build-aax-library.sh x86_64
fi
for target in aarch64-apple-darwin x86_64-apple-darwin; do
    rustup target list --installed | grep -qx "$target" || { echo "Run: rustup target add $target" >&2; exit 1; }
    MACOSX_DEPLOYMENT_TARGET=11.0 cargo build --release --locked --target "$target" -p og-formats -p og-server
done

mkdir -p target/universal
for name in libog_formats.dylib og-server; do
    lipo -create "target/aarch64-apple-darwin/release/$name" "target/x86_64-apple-darwin/release/$name" -output "target/universal/$name"
    lipo "target/universal/$name" -verify_arch arm64 x86_64
    if otool -L "target/universal/$name" | grep -q '/opt/homebrew/'; then
        echo "ERROR: $name still references a Homebrew library" >&2
        exit 1
    fi
done
echo "Built universal binaries in $og_root/target/universal"
