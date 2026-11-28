#!/usr/bin/env bash
# OpenGridder CLAP, LV2 and VST3 plug-ins for Linux (run on Linux). They connect to an
# OpenGridder Server on a Mac. Output: dist/linux.
#   usage: build-linux.sh <OpenPluginSDK checkout at the rev in Cargo.toml> <vst3sdk>
set -euo pipefail

sdk="${1:?usage: build-linux.sh <OpenPluginSDK dir> <vst3sdk dir>}"
vst3="${2:?usage: build-linux.sh <OpenPluginSDK dir> <vst3sdk dir>}"
og_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
source "$og_root/scripts/build-info.sh"

"$sdk/scripts/build_plugin_linux.sh" \
    --manifest-path "$og_root/crates/og-insert/Cargo.toml" --name OpenGridder --version "${OG_VERSION%%-*}" \
    --manufacturer OpenGrid --ttl-bin og-lv2-ttl --formats clap,lv2,vst3 --vst3-sdk "$vst3" \
    --out "$og_root/dist/linux"
cp "$og_root/LICENSE" "$og_root/COPYING" "$og_root/THIRD_PARTY_LICENSES.md" "$og_root/dist/linux/"
cp "$og_root/Documentation/Install-Windows-Linux.txt" "$og_root/dist/linux/Install.txt"
