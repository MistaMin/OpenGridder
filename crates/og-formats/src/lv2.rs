//! Use OpenPluginSDK's LV2 bridge over the same insert as CLAP. `og-lv2-ttl` writes the
//! bundle's Turtle files from it.
openplugin::targets::export_lv2!(og_plugin::NetworkInsert);
