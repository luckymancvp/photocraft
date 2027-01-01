//! The grid-fitted raster of Sharp type, off unless [`GRID_FIT_ENV`] asks for it.
//!
//! It draws Sharp type as Photoshop does. Every value here was fitted to Photoshop's own pixels of
//! 98 type layers, all Sharp, in fonts with TrueType hinting programs and one without. The mean
//! absolute difference fell from 22.4% with the standard raster to 8.8% with all of them together.
//!
//! [`crate::TextEngine::layout`] marks a layout with the choice ([`crate::TextLayout::grid_fit`]),
//! so a layout is measured, outlined and drawn by the same rules.

use std::collections::HashMap;

use photocraft_doc::text::AntiAlias;
use photocraft_geom::Affine;
use skrifa::MetadataProvider;
use skrifa::instance::{LocationRef, NormalizedCoord, Size};
use skrifa::outline::{Engine, HintingInstance, HintingOptions, SmoothMode, Target};
use skrifa::raw::TableProvider;

use crate::embolden::Outline;
use crate::layout::{GlyphOrient, PlacedGlyph, TextLayout};
use crate::raster::Xform;
use crate::render::vertical_scale;
use crate::warp::Warp;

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
/// 11 degrees, but that was measured before [`FAUX_BOLD`] was fitted. Fit it again with both in
/// place, against Photoshop's pixels; until then the one slant serves both.
const FAUX_ITALIC_SLANT: f32 = 0.15;

/// How faux bold thickens a glyph, in units of its bold radius ([`crate::render::faux_bold_radius`]).
struct FauxBold {
    /// Growth on the left and on the right, and above and below.
    grow: (f64, f64),
    /// Move of the thickened outline, right and up.
    shift: (f64, f64),
}

/// Measured: Photoshop thickens less vertically than horizontally, and a glyph's left and top edges
/// stay where they are, so all of the weight goes to the right and downwards. The standard raster
/// grows every side by one radius and moves nothing.
const FAUX_BOLD: FauxBold = FauxBold { grow: (1.0, 0.5), shift: (1.0, -0.5) };

/// How the font's own TrueType program fits its glyphs to the pixel grid. Measured: Photoshop's
/// Sharp type has the heights and stem edges of hinted glyphs, at the widths and positions of
/// unhinted ones. Preserving linear metrics ignores every horizontal move of the program, also in
/// fonts that ask for them, so hinting moves points up and down only.
///
/// A font that allows whole sizes only (bit 3 of its `head` flags) is hinted at the nearest whole
/// number of pixels per em. At a size between two its glyphs, not their places, are that much wider
/// or narrower. The values here were measured with this in effect.
const HINTING: HintingOptions = HintingOptions {
    // Never skrifa's automatic hinter: a font without a program is drawn unhinted.
    engine: Engine::Interpreter,
    target: Target::Smooth { mode: SmoothMode::Normal, symmetric_rendering: true, preserve_linear_metrics: true },
};

/// Fractions of a pixel a baseline is rounded to before it is rounded to a whole pixel, as the 26.6
/// fixed-point numbers of TrueType. Measured: a baseline at 648.497 is drawn at 649, which rounding
/// once would put at 648.
const BASELINE_STEPS: f64 = 64.0;

/// The largest glyph size hinted, in pixels per em. Far above it the fixed-point numbers of the
/// hinter overflow, and hinting moves nothing one could see.
const MAX_HINTED_PPEM: f64 = 16384.0;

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

/// Thickens `outline`, a faux bold glyph of `layout`, by the bold radius `r`.
pub(crate) fn embolden(layout: &TextLayout, outline: &mut Outline, r: f64) {
    if layout.grid_fit {
        let FauxBold { grow, shift } = FAUX_BOLD;
        outline.embolden_xy(r * grow.0, r * grow.1);
        outline.translate(r * shift.0, r * shift.1);
    } else {
        outline.embolden(r);
    }
}

/// The whole pixel the baseline `y` is drawn at: to 1/64 pixel first, then to a pixel, halves down
/// the page both times.
fn snap_baseline(y: f64) -> f64 {
    ((y * BASELINE_STEPS + 0.5).floor() / BASELINE_STEPS + 0.5).floor()
}

/// The hinting programs of one render's fonts, each run at the size its glyphs have in the document.
pub(crate) struct Hinter {
    /// Text space → document, where the pixel grid is. The passes of a render draw at offsets of
    /// their own; fitting every one of them in the document keeps them in step.
    document: Xform,
    /// By face and vertical scale ([`Self::key`]).
    programs: HashMap<(u32, u64), HintingInstance>,
}

/// A glyph fitted to the pixel grid.
pub(crate) struct Fit<'a> {
    pub instance: &'a HintingInstance,
    /// The size `instance` draws at, in text sizes.
    pub scale: f64,
    /// The outline `instance` draws → text space, on its snapped baseline.
    pub glyph: Xform,
}

impl Hinter {
    /// `None` when nothing is hinted: the standard raster, a mode other than Sharp, vertical, warped,
    /// turned, slanted or mirrored type, and fonts without a TrueType program.
    pub(crate) fn new(layout: &TextLayout, transform: &Affine, antialias: AntiAlias, warp: Option<&Warp>) -> Option<Hinter> {
        let [a, b, c, d, ..] = transform.m;
        let upright = a > 0.0 && d > 0.0 && b.abs() <= 1e-9 && c.abs() <= 1e-9;
        if !layout.grid_fit || antialias != AntiAlias::Sharp || warp.is_some() || layout.vertical || !upright {
            return None;
        }
        let mut programs = HashMap::new();
        for g in &layout.glyphs {
            let (Some(face), Some(st)) = (layout.faces.get(g.face as usize), layout.styles.get(g.style as usize)) else { continue };
            let vs = vertical_scale(st);
            let key = Self::key(g, vs);
            if programs.contains_key(&key) {
                continue;
            }
            let ppem = f64::from(face.size_px) * vs * d;
            let Ok(font) = skrifa::FontRef::from_index(face.font.data.as_ref(), face.font.index) else { continue };
            let outlines = font.outline_glyphs();
            if font.glyf().is_err() || !outlines.prefer_interpreter() || !(ppem > 0.0 && ppem <= MAX_HINTED_PPEM) {
                continue;
            }
            let coords: Vec<NormalizedCoord> = face.coords.iter().map(|&c| NormalizedCoord::from_bits(c)).collect();
            if let Ok(program) = HintingInstance::new(&outlines, Size::new(ppem as f32), LocationRef::new(&coords), HINTING) {
                programs.insert(key, program);
            }
        }
        (!programs.is_empty()).then_some(Hinter { document: Xform(transform.m), programs })
    }

    fn key(g: &PlacedGlyph, vertical_scale: f64) -> (u32, u64) {
        (g.face, vertical_scale.to_bits())
    }

    /// Fits `g`, whose unhinted outline `glyph` maps to text space; `None` leaves it unhinted.
    pub(crate) fn fit(&self, g: &PlacedGlyph, glyph: &Xform) -> Option<Fit<'_>> {
        if g.orient != GlyphOrient::Horizontal {
            return None;
        }
        // The map of a horizontal glyph turns its y axis over and scales it vertically.
        let vs = -glyph.0[3];
        let instance = self.programs.get(&Self::key(g, vs))?;
        let down = self.document.0[3];
        let scale = vs * down;
        let mut glyph = *glyph;
        let (_, y) = self.document.apply(glyph.0[4], glyph.0[5]);
        glyph.0[5] += (snap_baseline(y) - y) / down;
        Some(Fit { instance, scale, glyph: glyph.mul(&Xform([1.0 / scale, 0.0, 0.0, 1.0 / scale, 0.0, 0.0])) })
    }
}

#[cfg(test)]
mod tests {
    use super::snap_baseline;

    #[test]
    fn baselines_round_to_a_64th_before_a_whole_pixel() {
        // 648.497 is 648.5 to the nearest 1/64, and a half goes down the page.
        assert_eq!(snap_baseline(648.497), 649.0);
        assert_eq!(snap_baseline(648.49), 648.0);
        assert_eq!(snap_baseline(649.2), 649.0);
        // Moving type by whole pixels moves its baseline by as many, above the canvas too.
        for step in 0..=128 {
            let y = f64::from(step) / 128.0;
            assert_eq!(snap_baseline(y - 3.0), snap_baseline(y) - 3.0, "{y}");
        }
    }
}
