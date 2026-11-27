#!/usr/bin/env bash
# Avid's AAXLibrary for one macOS architecture, compiled from the sources in the licensed AAX
# SDK (the SDK ships it prebuilt for arm64 only). Nothing from the SDK enters the repository:
# the output goes to build/deps/<arch>/libAAXLibrary_libcpp.a.
#   usage: AAX_SDK_ROOT=/path/to/aax-sdk build-aax-library.sh x86_64|arm64
set -euo pipefail

arch="${1:?usage: build-aax-library.sh x86_64|arm64}"
sdk="${AAX_SDK_ROOT:-/Volumes/Developer 2/SDKs/aax-sdk-2-8-1}"
og_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
out="$og_root/build/deps/$arch"
[ -f "$sdk/Interfaces/AAX.h" ] || { echo "AAX SDK not found at $sdk (set AAX_SDK_ROOT)" >&2; exit 1; }

rm -rf "$out/aax-obj"
mkdir -p "$out/aax-obj"
for file in "$sdk"/Libs/AAXLibrary/source/*.cpp "$sdk"/Libs/AAXLibrary/source/*.OSX.mm "$sdk"/Interfaces/*.cpp; do
    [ -e "$file" ] || continue
    case "$file" in
        *.Win.cpp) continue ;;
    esac
    /usr/bin/clang++ -std=c++17 -arch "$arch" -mmacosx-version-min=11.0 -O2 -fPIC -w -DMAC_VERSION=1 \
        -I "$sdk/Interfaces" -I "$sdk/Interfaces/ACF" -I "$sdk/Libs/AAXLibrary/include" \
        -c "$file" -o "$out/aax-obj/$(basename "$file").o"
done
rm -f "$out/libAAXLibrary_libcpp.a"
/usr/bin/libtool -static -o "$out/libAAXLibrary_libcpp.a" "$out/aax-obj/"*.o 2>/dev/null
echo "Built $out/libAAXLibrary_libcpp.a ($(lipo -archs "$out/libAAXLibrary_libcpp.a"))"
