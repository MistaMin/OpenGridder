//! The plug-in entry points of `og_plugin::NetworkInsert` for Windows and Linux builds
//! (`scripts/build-linux.sh`, `scripts/build-windows.ps1`). macOS ships `og-formats`.

pub use og_plugin::NetworkInsert;

openplugin::targets::export_clap!(og_plugin::NetworkInsert);
openplugin::targets::export_lv2!(og_plugin::NetworkInsert);
openplugin::targets::export_shell!(og_plugin::NetworkInsert);
