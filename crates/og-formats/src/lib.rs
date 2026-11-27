//! Format entry points for the OpenGridder insert.
//!
//! AU, VST3 and AAX use `bridge` (and the Cocoa editor in `native`). CLAP and LV2 export
//! `og_plugin::NetworkInsert` through OpenPluginSDK. Sockets stay on the network threads.

mod bridge;
mod au;
mod clap;
mod lv2;
mod vst3;
