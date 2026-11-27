# Third-party licences and SDK boundaries

OpenGridder's own source in this repository is MIT-licensed unless a file says
otherwise. Externally supplied SDKs keep their own licences and are never
relicensed or copied into this repository.

| Dependency | Use | Licence / source |
| --- | --- | --- |
| Avid AAX SDK | AAX interface adapter and SDK support library | Avid AAX SDK licence; supplied externally. See the installed SDK's licence and https://developer.avid.com/aax/ |
| Avid RTAS/TDM SDK | Private RTAS/TDM adapters only | Avid RTAS/TDM SDK licence; supplied externally by the licensed builder. Not in this repository and not uploaded. |
| OpenPluginSDK | Shared plug-in ABI used by the formats | Its own licence; local dependency path |
| Steinberg VST3 SDK | VST3 interface and host helpers | Steinberg VST3 licence; supplied externally, source not vendored |
| Apple SDKs and frameworks | macOS builds and system frameworks | Apple SDK licence; used as compiler/linker inputs |
| lilv, serd, sord, sratom, zix | LV2 hosting, linked statically into the server | ISC (text below); https://drobilla.net |
| LV2 headers | LV2 hosting | ISC; https://lv2plug.in |
| CLAP headers | CLAP hosting | MIT; https://github.com/free-audio/clap |
| Rust crates | Server, plug-in, protocol and tooling | Licences in `Cargo.lock` and the crates' own metadata |

## RTAS and TDM are freeware, not open source

The RTAS/TDM adapter source, the Avid-SDK integration and the DSP firmware
integration live in the private repository
`MistaMin/OpenGridder-Legacy-Wrappers`. The compiled RTAS/TDM bundles may be
distributed free of charge as freeware with their notices, but their source is
not published and is not covered by this repository's MIT licence. No Avid SDK
source, headers or tools are distributed there. The compiled RTAS/TDM bundles
statically link plug-in-library object code from the separately licensed Avid
SDK; that linked code remains governed by the Avid SDK licence. See that
repository's `LICENSE` and `THIRD_PARTY_LICENSES.md`, and `LEGACY.md` here.

AAX, Pro Tools, Avid, RTAS, TDM, HD Accel, Control|24 and C|24 are trademarks
of Avid Technology, Inc. VST is a trademark of Steinberg Media Technologies
GmbH. Audio Units and Apple are trademarks of Apple Inc. All other names belong
to their owners.

This project is not affiliated with, sponsored by or endorsed by Avid.

## lilv, serd, sord, sratom and zix

    lilv-0.28.0: Copyright 2011-2026 David Robillard <d@drobilla.net>
    serd-0.32.10: Copyright 2011-2025 David Robillard <d@drobilla.net>
    sord-0.16.22: Copyright 2011-2026 David Robillard <d@drobilla.net>
    sratom-0.6.22: Copyright 2012-2026 David Robillard <d@drobilla.net>
    zix-v0.8.2: Copyright 2011-2022 David Robillard <d@drobilla.net>

    Permission to use, copy, modify, and/or distribute this software for any
    purpose with or without fee is hereby granted, provided that the above
    copyright notice and this permission notice appear in all copies.
    
    THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH
    REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY AND
    FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT,
    INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES WHATSOEVER RESULTING FROM
    LOSS OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR
    OTHER TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR
    PERFORMANCE OF THIS SOFTWARE.
