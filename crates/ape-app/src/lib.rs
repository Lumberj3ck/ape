//! The app, which `main.rs` starts on a computer, and the crate `ape-android` on a phone.

mod addons;
mod base;
mod bucket;
mod canvas;
mod commands;
mod daily;
mod editor;
mod find;
mod fold;
mod formula;
mod graph;
mod history;
mod icon;
mod images;
mod kit;
mod math;
pub mod obsidian;
mod palettes;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod pdf;
mod props;
mod query;
mod queue;
mod reader;
pub mod settings;
mod sync;
mod tables;
mod theme;
pub mod touch;
pub mod ui;
mod vim;
mod wheel;
mod workspace;
mod write;

