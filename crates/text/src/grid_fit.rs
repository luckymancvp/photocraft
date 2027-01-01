//! The grid-fitted raster of Sharp type, off unless [`GRID_FIT_ENV`] asks for it.
//!
//! It draws Sharp type as Photoshop does. Every value here was fitted to Photoshop's own pixels of
//! 98 type layers, all Sharp, in fonts with TrueType hinting programs and one without. The mean
//! absolute difference fell from 22.4% with the standard raster to 8.8% with all of them together.
//!
//! [`crate::TextEngine::layout`] marks a layout with the choice ([`crate::TextLayout::grid_fit`]),
//! so a layout is measured, outlined and drawn by the same rules.

use photocraft_doc::text::AntiAlias;

use crate::layout::TextLayout;

/// The environment variable that turns the grid-fitted raster on: any value but `0` and the empty
/// one. Read once per process.
const GRID_FIT_ENV: &str = "PHOTOCRAFT_GRID_FIT_SHARP";

/// The mode whose coverage curve grid-fitted Sharp type takes: Smooth's, opacity equal to the
/// covered area. Measured: Photoshop's Sharp edges follow the area linearly, and the standard
/// raster's `area^2.2` draws them too thin.
const SHARP_COVERAGE: AntiAlias = AntiAlias::Smooth;

/// The slant of faux italic: how far right a point moves per unit above the baseline, 8.53 degrees.
/// Measured; the standard 12 degrees ([`crate::render::FAUX_ITALIC_DEG`]) leans too far.
///
/// TODO: type that is both faux bold and faux italic got worse with this slant. It preferred 10 to
/// 11 degrees, but that was measured before faux bold was fitted. Fit it again with both in
/// place, against Photoshop's pixels; until then the one slant serves both.
const FAUX_ITALIC_SLANT: f32 = 0.15;

/// Whether new layouts are drawn with the grid-fitted raster.
pub(crate) fn enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| turned_on(std::env::var_os(GRID_FIT_ENV).as_deref()))
}

pub(crate) fn turned_on(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_some_and(|v| !v.is_empty() && v != "0")
}

/// The anti-alias mode whose coverage curve ([`crate::render::shape_antialias_coverage`]) draws
/// `layout` in `antialias`.
pub(crate) fn coverage_mode(layout: &TextLayout, antialias: AntiAlias) -> AntiAlias {
    if layout.grid_fit && antialias == AntiAlias::Sharp { SHARP_COVERAGE } else { antialias }
}

/// The angle faux italic leans in `layout`, in degrees.
pub(crate) fn faux_italic_degrees(layout: &TextLayout) -> f32 {
    if layout.grid_fit { FAUX_ITALIC_SLANT.atan().to_degrees() } else { crate::render::FAUX_ITALIC_DEG }
}
