//! Logical pixels, before GPUI's per-window scale factor.
#[cfg(target_os = "windows")]
pub const MONO: &str = "Consolas";
#[cfg(not(target_os = "windows"))]
pub const MONO: &str = "Menlo";

pub const BODY: f32 = 13.;
pub const META: f32 = 12.;
pub const FIELD: f32 = 14.;
pub const TITLE: f32 = 15.;
pub const ICON: f32 = 16.;
pub const SMALL_ICON: f32 = 14.;
pub const CONTROL: f32 = 34.;
pub const COMPACT: f32 = 29.;
pub const CONTROL_RADIUS: f32 = 7.;
pub const COMPACT_RADIUS: f32 = 6.;
pub const ICON_RADIUS: f32 = 5.;
pub const HINT_WIDTH: f32 = 430.;
pub const GAP: f32 = 7.;
pub const INSET: f32 = 12.;
