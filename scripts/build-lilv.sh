#!/usr/bin/env bash
# Static lilv (with serd, sord, sratom and zix) for one macOS architecture, built from the
# upstream release sources for macOS 11. Homebrew ships only the host's architecture, and a
# universal OpenGridder Server needs both. Output: build/deps/<arch>/liblilv-static.a
#   usage: build-lilv.sh arm64|x86_64
set -euo pipefail

arch="${1:?usage: build-lilv.sh arm64|x86_64}"
og_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
out="$og_root/build/deps/$arch"
src="$og_root/build/deps/src"
lv2_include="${LV2_INCLUDE:-$(brew --prefix lv2)/include}"
packages=(lilv serd sord sratom zix)

mkdir -p "$out/obj" "$src"
brew fetch --quiet --build-from-source "${packages[@]}" >/dev/null
for package in "${packages[@]}"; do
    tar -xf "$(brew --cache --build-from-source "$package")" -C "$src"
done
lilv=$(echo "$src"/lilv-*); serd=$(echo "$src"/serd-*); sord=$(echo "$src"/sord-*)
sratom=$(echo "$src"/sratom-*); zix=$(echo "$src"/zix-*)

flags=(-arch "$arch" -mmacosx-version-min=11.0 -O2 -fPIC -w
    -DLILV_STATIC -DLILV_INTERNAL -DSERD_STATIC -DSORD_STATIC -DSRATOM_STATIC -DZIX_STATIC -DHAVE_POSIX_FADVISE=0 -DHAVE_SEM_TIMEDWAIT=0
    "-DLILV_VERSION=\"${lilv##*-}\""
    "-DLILV_DEFAULT_LV2_PATH=\"~/Library/Audio/Plug-Ins/LV2:~/.lv2:/usr/local/lib/lv2:/usr/lib/lv2:/Library/Audio/Plug-Ins/LV2\""
    -I "$lilv/include" -I "$serd/include" -I "$sord/include" -I "$sratom/include" -I "$zix/include" -I "$lv2_include")

rm -f "$out/obj/"*.o
for file in "$lilv"/src/*.c "$serd"/src/*.c "$sord"/src/*.c "$sratom"/src/*.c "$zix"/src/*.c "$zix"/src/posix/*.c "$zix"/src/darwin/*.c; do
    case "$(basename "$file")" in serdi.c | sordi.c | sord_validate.c) continue ;; esac
    relative="${file#"$src"/}"
    # Each library keeps its private headers beside its sources.
    /usr/bin/clang "${flags[@]}" -std=gnu11 -I "$(dirname "$file")" -c "$file" -o "$out/obj/$(printf '%s' "$relative" | tr / _).o"
done
rm -f "$out/liblilv-static.a"
/usr/bin/libtool -static -o "$out/liblilv-static.a" "$out/obj/"*.o
echo "Built $out/liblilv-static.a ($(lipo -archs "$out/liblilv-static.a"))"
