//! The grid-fitted raster of Sharp type, off unless [`GRID_FIT_ENV`] asks for it.
//!
//! It draws upright Sharp type the way Photoshop does, step by step. The steps were read off text
//! set in Photoshop 2020 for the purpose (one property varied at a time), not tuned for likeness:
//!
//! 1. The size is rounded, across and down: to whole pixels for fonts that ask for it (bit 3 of the
//!    `head` flags) and whose TrueType program runs, to quarter pixels otherwise.
//! 2. The font's program moves points vertically, as an engine from before ClearType runs it
//!    ([`Target::LegacyGray`]). Programs can refuse: many do for slanted or stretched type.
//! 3. Faux italic slants by 10 degrees, in font space.
//! 4. The pen is rounded to a part of a pixel that depends on the size, the baseline to a pixel.
//!    Upright PostScript stems are fitted from there.
//! 5. A pixel is 16 samples, 8 across and 2 down for hinted glyphs, 4 by 4 for the others.
//! 6. Faux bold repeats the samples to the right and down ([`Raster`]); above 100 pixels per em it
//!    thickens the outline on every side instead ([`OUTLINE_BOLD`]).
//! 7. Thin stems of small type are widened ([`Raster::dark`], [`Raster::away`]).
//! 8. The number of samples inside gives one of 16 levels of opacity.
//!
//! [`crate::TextEngine::layout`] marks a layout with the choice ([`crate::TextLayout::grid_fit`]),
//! so a layout is measured, outlined and drawn by the same rules.

use std::collections::HashMap;

use photocraft_doc::text::AntiAlias;
use photocraft_geom::Affine;
use skrifa::MetadataProvider;
use skrifa::instance::{LocationRef, NormalizedCoord, Size};
use skrifa::outline::{DrawSettings, Engine, HintingInstance, HintingOptions, LegacyTransform, OutlineGlyphCollection, Target};
use skrifa::raw::TableProvider;

use crate::embolden::Outline;
use crate::layout::{GlyphOrient, PlacedGlyph, TextLayout};
use crate::raster::{Bounds, Line, LineSink, Pen, Xform};
use crate::warp::Warp;

/// The environment variable that turns the grid-fitted raster on: any value but `0` and the empty
/// one. Read once per process.
const GRID_FIT_ENV: &str = "PHOTOCRAFT_GRID_FIT_SHARP";

/// The mode whose coverage curve grid-fitted Sharp type takes: Smooth's, opacity equal to the
/// covered area.
const SHARP_COVERAGE: AntiAlias = AntiAlias::Smooth;

/// The slant of faux italic, in degrees.
const FAUX_ITALIC_DEG: f32 = 10.0;

/// Faux bold repeats a glyph over this part of its size to the right.
const FAUX_BOLD: f64 = 1.0 / 36.0;

/// How far faux bold repeats down, in ems: half of what it adds to an advance.
const BOLD_DOWN: f64 = 0.0135;

/// Above this many pixels per em across, faux bold thickens the outline by half of [`FAUX_BOLD`] on every
/// side. Seen in all sizes from 10 to 108 pixels: up to 100 a faux bold glyph starts where the plain
/// one does, from 101 on it reaches past it to the left and up too.
const OUTLINE_BOLD: f64 = 100.0;

/// Type whose stems are thinner than this many pixels gets darker, by one step more below each width:
/// a step widens what is inside by a sample on both sides, in one more of the four rows of samples of
/// every pixel and, up and down, in one more of its four columns.
///
/// The widths differ a little between fonts, for a reason not known: Photoshop 2020 changes steps at
/// 2.13, 1.37, 0.83 and 0.615 pixels in Vox Round and at 2.17, 1.33, 0.895 and 0.635 in
/// Segoe UI Light. These are the middles.
const THIN_STEMS: [f64; 4] = [2.15, 1.35, 0.86, 0.625];

/// The same for type whose program fits it to the rows of pixels: it darkens across only, in both of
/// its two rows of samples and then by a second sample in one of them. Measured, like the widths
/// above, on 200 lines of 10 fonts that Photoshop 2020 drew with stems from 0.15 to 2.2 pixels, and
/// then to a hundredth on scales of Segoe UI and Segoe UI Light around each width, at two sizes.
const THIN_HINTED_STEMS: [f64; 3] = [2.18, 1.32, 0.57];

/// Type is stretched when its sizes across and down differ by more than this part, which only keeps
/// rounding in a layer's transform from counting.
const STRETCHED: f64 = 1e-3;

/// The same for the fitted stems of PostScript outlines: below each width they grow by another eighth
/// of a pixel. Photoshop's stems of `l` and `H` at the 80 sizes from 8 to 27.75 pixels, a quarter
/// pixel apart, are all as wide as this and [`Raster::away`] make them.
const THIN_FITTED_STEMS: [f64; 4] = [2.1875, 1.6875, 1.0625, 0.8125];

/// Samples per pixel, and the highest level of opacity they give.
const SAMPLES: u32 = 16;
const LEVELS: u32 = 15;

/// Fractions of a pixel a baseline is rounded to before it is rounded to a whole pixel, as the 26.6
/// fixed-point numbers of TrueType. Measured: a baseline at 648.497 is drawn at 649, which rounding
/// once would put at 648.
const BASELINE_STEPS: f64 = 64.0;

/// The largest glyph size drawn on the grid, in pixels per em. Far above it the fixed-point numbers
/// of the hinter overflow, and the grid changes nothing one could see.
const MAX_PPEM: f64 = 2048.0;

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
    if layout.grid_fit { FAUX_ITALIC_DEG } else { crate::render::FAUX_ITALIC_DEG }
}

/// Where Photoshop underlines type of `font`, in ems: the top of the line below the baseline, and
/// its thickness. The line lies halfway between the font's own underline and one that would touch
/// the bottom of the font's bounding box. Drawn by Photoshop for 24 fonts at 250 pixels, and within
/// the 1/15 of a pixel its opacity can tell. PostScript fonts say where in their own table.
pub(crate) fn underline(font: &skrifa::FontRef) -> Option<(f32, f32)> {
    let head = font.head().ok()?;
    let upem = f32::from(head.units_per_em()).max(1.0);
    let post = font.post().ok()?;
    let postscript = font.cff().ok().and_then(|cff| {
        let data = cff.offset_data().as_bytes();
        let meta = skrifa::raw::ps::cff::CffFontRef::new_cff(data, 0, None).ok()?.metadata()?;
        Some((meta.underline_position().to_f32(), meta.underline_thickness().to_f32()))
    });
    let (position, thickness) = postscript.unwrap_or((post.underline_position().to_i16().into(), post.underline_thickness().to_i16().into()));
    let bottom = f32::from(head.y_min());
    Some((-(position + bottom + thickness) / 2.0 / upem, thickness / upem)).filter(|&(_, size)| size > 0.0)
}

/// Thickens `outline`, a faux bold glyph of `layout` that is not drawn on the grid, by the bold
/// radius `r`: for the grid-fitted rules to the right and half as much down, like [`Raster`].
pub(crate) fn embolden(layout: &TextLayout, outline: &mut Outline, r: f64) {
    if layout.grid_fit {
        outline.embolden_xy(r, r / 2.0);
        outline.translate(r, -r / 2.0);
    } else {
        outline.embolden(r);
    }
}

/// The whole pixel the baseline `y` is drawn at: to 1/64 pixel first, then to a pixel, halves down
/// the page both times.
fn snap_baseline(y: f64) -> f64 {
    half_up(half_up(y * BASELINE_STEPS) / BASELINE_STEPS)
}

/// Whether faux bold at `size` pixels per em, across and down, thickens the outline.
fn outline_bold(size: (f64, f64)) -> bool {
    size.0 > OUTLINE_BOLD
}

fn half_up(v: f64) -> f64 {
    (v + 0.5).floor()
}

/// The places the pen is rounded to, per pixel, for type `ppem` pixels wide per em: small type is
/// placed more finely.
fn pen_steps(ppem: f64) -> f64 {
    if ppem < 24.0 {
        4.0
    } else if ppem < 32.0 {
        2.0
    } else {
        1.0
    }
}

/// How the samples of a glyph make its pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Raster {
    /// Samples per pixel, across and down.
    grid: (usize, usize),
    /// How many samples faux bold repeats the glyph over, right and down.
    bold: (usize, usize),
    /// The steps thin stems are widened by: [`THIN_STEMS`] or [`THIN_HINTED_STEMS`].
    dark: usize,
    /// How many samples a stem grows by, away from its edge that is fitted to a pixel.
    away: usize,
}

impl Raster {
    /// For a glyph of `size` pixels per em, across and down, whose stems are `stem` pixels wide.
    fn new(hinted: bool, fitted: bool, size: (f64, f64), stem: Option<f64>, bold: bool, slant: f64) -> Raster {
        let thinner = |widths: &[f64]| stem.map_or(0, |stem| widths.iter().filter(|&&thin| stem < thin).count());
        let fitted = fitted && !bold;
        let away = if fitted { thinner(&THIN_FITTED_STEMS) } else { 0 };
        let grid = if hinted || away > 0 { (8, 2) } else { (4, 4) };
        let bold = if bold && !outline_bold(size) {
            let down = size.1 * FAUX_BOLD / 2.0;
            // The copies below lean back to the left, so a slanted glyph grows by that much more.
            let right = half_up((size.0 * FAUX_BOLD + down * slant) * grid.0 as f64);
            // Measured at 20 sizes from 18 to 80 pixels: where the next row starts to count.
            let rows = (size.1 * BOLD_DOWN * grid.1 as f64 + if hinted { 0.68 } else { 0.54 }).floor();
            (right as usize, rows as usize)
        } else {
            (0, 0)
        };
        let dark = match (fitted, hinted) {
            (true, _) => 0,
            (_, true) => thinner(&THIN_HINTED_STEMS),
            _ => thinner(&THIN_STEMS),
        };
        Raster { grid, bold, dark, away }
    }

    /// How far faux bold reaches to the right and down, in pixels.
    pub(crate) fn growth(&self) -> Option<(f64, f64)> {
        (self.bold != (0, 0)).then(|| (self.bold.0 as f64 / self.grid.0 as f64, self.bold.1 as f64 / self.grid.1 as f64))
    }

    /// Widens every run of samples inside by [`Self::away`]: to the right if it starts at the edge of a
    /// pixel, to the left if it ends at one, and on both sides if neither was fitted.
    fn grow_away(&self, lines: &[Line], turns: &mut [i16], (left, top): (i64, i64), (cols, rows): (usize, usize)) {
        let (nx, ny) = self.grid;
        for (r, turns) in turns.chunks_mut(cols + 1).enumerate() {
            let y = top as f64 + (r as f64 + 0.5) / ny as f64;
            // Where the outline crosses this row at the edge of a pixel, in samples.
            let mut edges = Vec::new();
            for &((ax, ay), (bx, by)) in lines {
                if (ay <= y) != (by <= y) {
                    let x = ax + (y - ay) * (bx - ax) / (by - ay) - left as f64;
                    if (x - x.round()).abs() < 1.0 / 128.0 {
                        edges.push(x.round() as usize * nx);
                    }
                }
            }
            let (mut winding, mut start, mut runs) = (0, 0, Vec::new());
            for (c, turn) in turns.iter_mut().enumerate() {
                let was = winding;
                winding += std::mem::take(turn);
                if was == 0 && winding != 0 {
                    start = c;
                } else if was != 0 && winding == 0 {
                    runs.push((start, c));
                }
            }
            for (start, end) in runs {
                let before = match (edges.contains(&start), edges.contains(&end)) {
                    (true, _) => 0,
                    (_, true) => self.away,
                    _ => self.away / 2,
                };
                turns[start.saturating_sub(before)] += 1;
                turns[(end + self.away - before).min(cols)] -= 1;
            }
        }
        debug_assert_eq!(turns.len(), (cols + 1) * rows);
    }

    /// Draws the closed outline `lines` (pixels, y down) into `cov`, `width` pixels wide.
    pub(crate) fn sample(&self, lines: &[Line], cov: &mut [f32], width: usize) {
        let mut b = Bounds::default();
        for &(p, q) in lines {
            b.add(p);
            b.add(q);
        }
        let Some([x0, y0, x1, y1]) = b.rect else { return };
        if width == 0 {
            return;
        }
        let (nx, ny) = self.grid;
        let (right, down) = self.growth().unwrap_or((0.0, 0.0));
        // The pixels touched, one more on every side for the darkening.
        let (left, top) = ((x0.floor() - 1.0) as i64, (y0.floor() - 1.0) as i64);
        let w = ((x1 + right).ceil() as i64 + 1 - left) as usize;
        let h = ((y1 + down).ceil() as i64 + 1 - top) as usize;
        let (cols, rows) = (w * nx, h * ny);
        // The winding number changes at samples; a sample on an edge belongs to its right side.
        let mut turns = vec![0i16; (cols + 1) * rows];
        for &((ax, ay), (bx, by)) in lines {
            let row = |y: f64| (((y - top as f64) * ny as f64 - 0.5).ceil().max(0.0) as usize).min(rows);
            let (from, to, turn) = if ay < by { (row(ay), row(by), 1) } else { (row(by), row(ay), -1) };
            for r in from..to {
                let y = top as f64 + (r as f64 + 0.5) / ny as f64;
                let x = ax + (y - ay) * (bx - ax) / (by - ay);
                let c = ((x - left as f64) * nx as f64 - 0.5 - 1e-9).ceil().clamp(0.0, cols as f64) as usize;
                turns[r * (cols + 1) + c] += turn;
            }
        }
        if self.away > 0 {
            self.grow_away(lines, &mut turns, (left, top), (cols, rows));
        }
        let mut inside = vec![false; cols * rows];
        for (r, row) in inside.chunks_mut(cols).enumerate() {
            let mut winding = 0;
            // Samples left of the current one that faux bold still repeats.
            let mut repeat = 0;
            for (c, s) in row.iter_mut().enumerate() {
                winding += turns[r * (cols + 1) + c];
                repeat = if winding != 0 { self.bold.0 + 1 } else { usize::saturating_sub(repeat, 1) };
                *s = repeat > 0;
            }
        }
        // Downwards, from the last row up so that only original rows are repeated.
        for r in (0..rows).rev() {
            let (above, row) = inside.split_at_mut(r * cols);
            for up in above.chunks(cols).rev().take(self.bold.1) {
                row[..cols].iter_mut().zip(up).for_each(|(s, &u)| *s |= u);
            }
        }
        // The rows of a pixel that darken, first to last, and in the finer grid its columns.
        let order: &[usize] = if ny == 2 { &[1, 0] } else { &[2, 1, 3, 0] };
        let reach = |line: usize| {
            let nth = order.iter().position(|&l| l == line % order.len()).unwrap_or(0);
            (self.dark + order.len() - 1 - nth) / order.len()
        };
        let mut counts = vec![0u32; w * h];
        for (r, row) in inside.chunks(cols).enumerate() {
            let across = reach(r);
            for c in 0..cols {
                let down = if ny == 2 { 0 } else { reach(c) };
                let on = row[c.saturating_sub(across)..(c + across + 1).min(cols)].contains(&true)
                    || (r.saturating_sub(down)..(r + down + 1).min(rows)).any(|r| inside[r * cols + c]);
                counts[r / ny * w + c / nx] += u32::from(on);
            }
        }
        for (i, &n) in counts.iter().enumerate().filter(|(_, n)| **n > 0) {
            let (x, y) = (left + (i % w) as i64, top + (i / w) as i64);
            if x < 0 || y < 0 || x >= width as i64 {
                continue;
            }
            let level = (n * LEVELS + SAMPLES / 2 - 1) / SAMPLES;
            if let Some(c) = cov.get_mut(y as usize * width + x as usize) {
                *c = c.max(level as f32 / LEVELS as f32);
            }
        }
    }
}

/// How the glyphs of one face are drawn at one size in one style.
struct Face {
    /// The font's program at that size, for each place of the pen in its pixel where that matters;
    /// none for a font without one or whose program declines.
    programs: Vec<HintingInstance>,
    /// The size outlines are drawn at, pixels per em.
    drawn: f64,
    /// The rounded size in the document, across and down.
    size: (f64, f64),
    /// The places the pen is rounded to, per pixel.
    pen_steps: f64,
    raster: Raster,
    /// How much faux bold thickens the outline on every side, at the drawn size.
    thicken: f64,
}

/// What tells apart the [`Face`]s of a layout: the face, its scales and slant, and faux bold.
type Key = (u32, [u64; 3], bool);

/// The faces of one render, each fitted to the size its glyphs have in the document.
pub(crate) struct Hinter {
    /// Text space → document, where the pixel grid is. The passes of a render draw at offsets of
    /// their own; fitting every one of them in the document keeps them in step.
    document: Xform,
    faces: HashMap<Key, Face>,
    /// The key of every glyph of the layout.
    keys: HashMap<(u32, u32), Key>,
}

/// A glyph fitted to the pixel grid.
pub(crate) struct Fit<'a> {
    pub instance: Option<&'a HintingInstance>,
    /// The drawn outline → text space, from its snapped pen.
    pub glyph: Xform,
    pub raster: Raster,
    pub thicken: f64,
}

/// The program of `outlines` at `size` pixels per em, when it runs.
fn program(outlines: &OutlineGlyphCollection, coords: &[NormalizedCoord], size: f64, target: Target) -> Option<HintingInstance> {
    // Never skrifa's automatic hinter: a font without a program is drawn unhinted.
    let options = HintingOptions { engine: Engine::Interpreter, target };
    HintingInstance::new(outlines, Size::new(size as f32), LocationRef::new(coords), options).ok().filter(HintingInstance::is_enabled)
}

/// The width of the stem of `l`, in ems, halfway up.
fn stem(font: &skrifa::FontRef, coords: &[NormalizedCoord]) -> Option<f64> {
    struct Crossings(f64, Vec<f64>);
    impl LineSink for Crossings {
        fn line(&mut self, (ax, ay): (f64, f64), (bx, by): (f64, f64)) {
            if (ay <= self.0) != (by <= self.0) {
                self.1.push(ax + (self.0 - ay) * (bx - ax) / (by - ay));
            }
        }
    }
    const EM: f32 = 1000.0;
    let outline = font.outline_glyphs().get(font.charmap().map('l')?)?;
    let settings = || DrawSettings::unhinted(Size::new(EM), LocationRef::new(coords));
    let mut b = Bounds::default();
    outline.draw(settings(), &mut Pen::new(&mut b, Xform::IDENTITY)).ok()?;
    let [_, y0, _, y1] = b.rect?;
    let mut at = Crossings((y0 + y1) / 2.0, Vec::new());
    outline.draw(settings(), &mut Pen::new(&mut at, Xform::IDENTITY)).ok()?;
    at.1.sort_by(f64::total_cmp);
    Some((at.1.get(1)? - at.1.first()?) / f64::from(EM))
}

impl Face {
    /// `exact` is the size in the document, across and down; `slant` the tangent of the lean.
    fn new(font: &skrifa::FontRef, coords: &[NormalizedCoord], text_size: f32, exact: (f64, f64), slant: f64, bold: bool) -> Face {
        let outlines = font.outline_glyphs();
        let quarters = (half_up(exact.0 * 4.0) / 4.0, half_up(exact.1 * 4.0) / 4.0);
        let truetype = font.glyf().is_ok();
        let stem = stem(font, coords).map(|s| s * exact.0);
        let mut face = Face { programs: Vec::new(), drawn: f64::from(text_size), size: quarters, pen_steps: pen_steps(exact.0), raster: Raster::new(false, false, exact, stem, bold, slant), thicken: 0.0 };
        // Glyph programs alone, without a font or control value program, are not run.
        let tables = [b"fpgm", b"prep"];
        if truetype && tables.iter().any(|t| font.table_data(skrifa::Tag::new(t)).is_some()) {
            let whole = font.head().is_ok_and(|head| head.flags().bits() & 8 != 0);
            let size = if whole { (half_up(exact.0).max(1.0), half_up(exact.1).max(1.0)) } else { quarters };
            let transform = if (exact.0 / exact.1 - 1.0).abs() > STRETCHED {
                LegacyTransform::Stretched
            } else if slant != 0.0 {
                LegacyTransform::Slanted
            } else {
                LegacyTransform::None
            };
            let target = Target::LegacyGray { transform, ppem_x: half_up(size.0 * 64.0) as i32, pen_x: 0 };
            face.programs.extend(program(&outlines, coords, size.1, target));
            if !face.programs.is_empty() {
                face = Face { drawn: size.1, size, raster: Raster::new(true, false, exact, stem, bold, slant), ..face };
            }
        } else if !truetype {
            // PostScript outlines keep the finer sizes and samples. Their hints put one edge of every
            // stem, upright ones included, on the edge of a pixel, so they are fitted where the pen is.
            // Slanted stems have no such edge and are left alone: no size across asks for that.
            let ppem_x = if slant == 0.0 { half_up(quarters.0 * 64.0) as i32 } else { 0 };
            let places = face.pen_steps as i32;
            face.programs = (0..places)
                .map_while(|place| {
                    let target = Target::LegacyGray { transform: LegacyTransform::None, ppem_x, pen_x: place * 64 / places };
                    program(&outlines, coords, quarters.1, target)
                })
                .collect();
            if !face.programs.is_empty() {
                face.drawn = quarters.1;
                face.raster = Raster::new(false, slant == 0.0, exact, stem, bold, slant);
            }
        }
        if bold && outline_bold(exact) {
            face.thicken = face.drawn * FAUX_BOLD / 2.0;
        }
        face
    }
}

impl Hinter {
    /// `None` when nothing is drawn on the grid: the standard raster, a mode other than Sharp, and
    /// vertical, warped, turned, slanted or mirrored type.
    pub(crate) fn new(layout: &TextLayout, transform: &Affine, antialias: AntiAlias, warp: Option<&Warp>) -> Option<Hinter> {
        let [a, b, c, d, ..] = transform.m;
        let upright = a > 0.0 && d > 0.0 && b.abs() <= 1e-9 && c.abs() <= 1e-9;
        if !layout.grid_fit || antialias != AntiAlias::Sharp || warp.is_some() || layout.vertical || !upright {
            return None;
        }
        let (mut faces, mut keys) = (HashMap::new(), HashMap::new());
        for g in &layout.glyphs {
            let (Some(face), Some(st)) = (layout.faces.get(g.face as usize), layout.styles.get(g.style as usize)) else { continue };
            if g.orient != GlyphOrient::Horizontal || keys.contains_key(&(g.face, g.style)) {
                continue;
            }
            let [hs, _, skew, vs, ..] = crate::render::glyph_xform(layout, g, face.skew_deg).0;
            let (vs, bold) = (-vs, st.faux_bold || face.embolden);
            let exact = (f64::from(face.size_px) * hs * a, f64::from(face.size_px) * vs * d);
            let drawable = |v: f64| v >= 1.0 && v <= MAX_PPEM;
            // One glyph off the grid would mix two rasters in a line.
            if !drawable(exact.0) || !drawable(exact.1) {
                return None;
            }
            let key = (g.face, [hs, skew, vs].map(f64::to_bits), bold);
            keys.insert((g.face, g.style), key);
            if faces.contains_key(&key) {
                continue;
            }
            let Ok(font) = skrifa::FontRef::from_index(face.font.data.as_ref(), face.font.index) else { continue };
            let coords: Vec<NormalizedCoord> = face.coords.iter().map(|&c| NormalizedCoord::from_bits(c)).collect();
            faces.insert(key, Face::new(&font, &coords, face.size_px, exact, skew / hs, bold));
        }
        (!faces.is_empty()).then_some(Hinter { document: Xform(transform.m), faces, keys })
    }

    fn face(&self, g: &PlacedGlyph) -> Option<&Face> {
        self.faces.get(self.keys.get(&(g.face, g.style))?)
    }

    /// The raster of `g`.
    pub(crate) fn raster(&self, g: &PlacedGlyph) -> Option<Raster> {
        self.face(g).map(|f| f.raster)
    }

    /// Fits `g`, whose unhinted outline `glyph` maps to text space.
    pub(crate) fn fit(&self, g: &PlacedGlyph, glyph: &Xform) -> Option<Fit<'_>> {
        let face = self.face(g)?;
        let [hs, _, skew, _, x, y] = glyph.0;
        let [across, _, _, down, ..] = self.document.0;
        let (px, py) = self.document.apply(x, y);
        let (sx, sy) = (face.size.0 / face.drawn / across, face.size.1 / face.drawn / down);
        let place = half_up(px * face.pen_steps);
        let (x, y) = (x + (place / face.pen_steps - px) / across, y + (snap_baseline(py) - py) / down);
        let instance = face.programs.get(place.rem_euclid(face.pen_steps) as usize).or(face.programs.first());
        Some(Fit { instance, glyph: Xform([sx, 0.0, skew / hs * sx, -sy, x, y]), raster: face.raster, thicken: face.thicken })
    }
}

#[cfg(test)]
mod tests {
    use super::{Raster, snap_baseline};

    /// Stems as Photoshop 2020 draws the `l` of a PostScript font: width of the outline, its edges
    /// once one is fitted to a pixel, and the samples inside of each pixel.
    #[test]
    fn fitted_stems_grow_away_from_their_pixel_edge() {
        let drawn: [(f64, (f64, f64), &[usize]); 8] = [
            (0.704, (1.0, 1.704), &[0, 16, 4]),
            (0.902, (1.098, 2.0), &[4, 16, 0]),
            (1.210, (1.0, 2.210), &[0, 16, 8]),
            (1.452, (1.0, 2.452), &[0, 16, 12]),
            (1.584, (1.416, 3.0), &[0, 14, 16]),
            (1.804, (1.196, 3.0), &[0, 14, 16]),
            (2.112, (1.888, 4.0), &[0, 4, 16, 16]),
            (2.376, (1.0, 3.376), &[0, 16, 16, 8]),
        ];
        for (stem, (x0, x1), want) in drawn {
            let corners = [(x0, 0.0), (x1, 0.0), (x1, 1.0), (x0, 1.0)];
            let lines: Vec<_> = (0..4).map(|i| (corners[i], corners[(i + 1) % 4])).collect();
            let mut cov = vec![0.0; 6];
            Raster::new(false, true, (20.0, 20.0), Some(stem), false, 0.0).sample(&lines, &mut cov, 6);
            let levels: Vec<usize> = cov.iter().map(|c| (c * 15.0).round() as usize).collect();
            let want: Vec<usize> = want.iter().map(|n| (n * 15 + 7) / 16).chain([0; 6]).take(6).collect();
            assert_eq!(levels, want, "stem {stem}");
        }
    }

    /// Upright and level strokes `thick` samples thick, the first sample of a pixel on, as Photoshop
    /// 2020 draws them for every step of darkening: Segoe UI Light's `l` and the bar of its `H`.
    #[test]
    fn thin_strokes_widen_by_a_sample_in_one_more_row_and_column_each_step() {
        for (stem, want) in [(2.2, [0, 12, 0]), (2.1, [1, 13, 0]), (1.0, [2, 14, 0]), (0.7, [3, 15, 0]), (0.5, [4, 16, 0])] {
            let raster = Raster::new(false, false, (16.0, 16.0), Some(stem), false, 0.0);
            let levels = |cov: &[f32]| cov.iter().map(|c| (c * 15.0).round() as usize).collect::<Vec<_>>();
            let want: Vec<usize> = want.iter().map(|n| (n * 15 + 7) / 16).collect();
            // A stem far taller than the row of pixels looked at, and the same lying down.
            let corners = [(1.0, -4.0), (1.75, -4.0), (1.75, 8.0), (1.0, 8.0)];
            let lines = |turn: bool| (0..4).map(|i| [corners[i], corners[(i + 1) % 4]].map(|(x, y)| if turn { (y, x) } else { (x, y) })).map(|[p, q]| (p, q)).collect::<Vec<_>>();
            let mut upright = vec![0.0; 9];
            raster.sample(&lines(false), &mut upright, 3);
            assert_eq!(levels(&upright[3..6]), want, "stem {stem}");
            let mut level = vec![0.0; 9];
            raster.sample(&lines(true), &mut level, 3);
            assert_eq!(levels(&[level[1], level[4], level[7]]), want, "bar {stem}");
        }
    }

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
