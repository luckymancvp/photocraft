//! Sharp type: the standard raster stays as it is, and what the grid-fitted one
//! ([`crate::grid_fit`]) changes.

use photocraft_color::PixelFormat;
use photocraft_doc::TextLayer;
use photocraft_doc::text::{AntiAlias, CharStyle, TextRun};
use photocraft_geom::Affine;

use crate::render::PathEl;
use crate::{Rendered, TextEngine, grid_fit, render};

fn sharp(text: &str, style: CharStyle, transform: [f64; 6]) -> TextLayer {
    TextLayer {
        text: text.into(),
        runs: vec![TextRun { len: text.len(), style }],
        antialias: AntiAlias::Sharp,
        transform: Affine { m: transform },
        ..Default::default()
    }
}

fn style(size_pt: f32) -> CharStyle {
    CharStyle { font_family: "Inter".into(), size_pt, ..Default::default() }
}

/// `layer` drawn by the grid-fitted raster (`on`) or the standard one, whatever the environment says.
fn draw(layer: &TextLayer, on: bool) -> Rendered {
    let mut layout = TextEngine::new().layout(layer, 72.0);
    layout.grid_fit = on;
    render::rasterize(&layout, &layer.transform, PixelFormat::RGBA8, layer.antialias)
}

fn pixels(r: &Rendered) -> Vec<f32> {
    r.surface.read_region(r.rect)
}

/// FNV-1a of the rectangle and the 8-bit pixels of `layer`.
fn fingerprint(layer: &TextLayer) -> u64 {
    let r = draw(layer, false);
    let rect = [r.rect.x0, r.rect.y0, r.rect.x1, r.rect.y1].into_iter().flat_map(i32::to_le_bytes);
    let pixels = pixels(&r).into_iter().map(|v| (v * 255.0).round() as u8);
    rect.chain(pixels).fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

/// The raster every document gets unless the grid-fitted one is asked for, pinned to the bytes
/// drawn before that one existed. A change here changes the look of everyone's Sharp type.
#[test]
fn the_standard_sharp_raster_is_unchanged() {
    const AT: [f64; 6] = [1.0, 0.0, 0.0, 1.0, 20.3, 648.497];
    let text = "Hamburgefonstiv 0123, gjpqy";
    let bold = |size| CharStyle { faux_bold: true, ..style(size) };
    let cases = [
        ("plain", sharp(text, style(13.7), AT), 0xbf14_8490_6126_7c1d),
        ("large", sharp(text, style(48.0), AT), 0x1274_fabc_0343_21f0),
        ("faux bold", sharp(text, bold(24.0), AT), 0x14d6_dfb4_9888_0510),
        ("faux italic", sharp(text, CharStyle { faux_italic: true, ..style(24.0) }, AT), 0x03a6_d322_2d80_db38),
        ("faux bold italic", sharp(text, CharStyle { faux_italic: true, ..bold(24.0) }, AT), 0x5f61_7da8_3435_546a),
        (
            "scaled",
            sharp(text, CharStyle { horizontal_scale: 0.9, vertical_scale: 1.2, ..style(18.0) }, [1.5, 0.0, 0.0, 1.5, 3.25, 40.6]),
            0x93a2_a52e_b36f_e851,
        ),
        ("turned", sharp(text, style(24.0), [0.8, 0.6, -0.6, 0.8, 50.0, 50.0]), 0xf205_17ca_b6a3_56af),
        ("mono", sharp(text, CharStyle { font_family: "JetBrains Mono".into(), ..style(17.0) }, AT), 0x5bef_eb19_368d_c70f),
    ];
    let got: Vec<(&str, u64)> = cases.iter().map(|(name, layer, _)| (*name, fingerprint(layer))).collect();
    let pinned: Vec<(&str, u64)> = cases.iter().map(|(name, _, pin)| (*name, *pin)).collect();
    assert_eq!(got, pinned);
}

#[test]
fn the_grid_fitted_raster_is_off_unless_asked_for() {
    let on = |v: &str| grid_fit::turned_on(Some(v.as_ref()));
    assert!(!grid_fit::turned_on(None) && !on("") && !on("0"));
    assert!(on("1"));
}

/// Turned type is never hinted, so only the coverage curve tells the two rasters apart there.
#[test]
fn grid_fitted_sharp_edges_follow_the_covered_area() {
    let turned = sharp("Rag", style(24.0), [0.8, 0.6, -0.6, 0.8, 50.0, 50.0]);
    let area = TextLayer { antialias: AntiAlias::Smooth, ..turned.clone() };
    assert_eq!(pixels(&draw(&turned, true)), pixels(&draw(&area, false)));
    assert_ne!(pixels(&draw(&turned, false)), pixels(&draw(&area, false)));
}

/// Every outline point of `text` (document space, y down), by the grid-fitted rules or the standard ones.
fn points(text: &str, style: CharStyle, on: bool) -> Vec<[f64; 2]> {
    let layer = sharp(text, style, Affine::IDENTITY.m);
    let mut layout = TextEngine::new().layout(&layer, 72.0);
    layout.grid_fit = on;
    render::outlines(&layout, &layer.transform, None)
        .into_iter()
        .flatten()
        .flat_map(|el| match el {
            PathEl::MoveTo(p) | PathEl::LineTo(p) => vec![p],
            PathEl::QuadTo(a, p) => vec![a, p],
            PathEl::CurveTo(a, b, p) => vec![a, b, p],
            PathEl::Close => Vec::new(),
        })
        .collect()
}

#[test]
fn grid_fitted_faux_italic_leans_three_right_per_twenty_up() {
    let upright = points("Hp", style(100.0), true);
    for (on, slant) in [(true, 0.15), (false, 12f64.to_radians().tan())] {
        let italic = points("Hp", CharStyle { faux_italic: true, ..style(100.0) }, on);
        assert_eq!(upright.len(), italic.len());
        for (u, i) in upright.iter().zip(&italic) {
            assert!((i[1] - u[1]).abs() < 1e-4, "only x moves: {u:?} {i:?}");
            assert!((i[0] - u[0] + slant * u[1]).abs() < 1e-4, "{on}: {u:?} leans to {i:?}");
        }
    }
}

/// The ink of `text` at the origin (x0, y0, x1, y1, y down), not rounded to pixels.
fn ink(text: &str, style: CharStyle, on: bool) -> [f64; 4] {
    let mut layout = TextEngine::new().layout(&sharp(text, style, Affine::IDENTITY.m), 72.0);
    layout.grid_fit = on;
    render::ink_bounds(&layout).unwrap()
}

#[test]
fn grid_fitted_faux_bold_grows_right_and_down() {
    let size = 72.0;
    let r = f64::from(render::faux_bold_radius(size));
    let bold = CharStyle { faux_bold: true, ..style(size) };
    let plain = ink("H", style(size), true);
    for (on, grown) in [(true, [0.0, 0.0, 2.0 * r, r]), (false, [-r, -r, r, r])] {
        let bold = ink("H", bold.clone(), on);
        for ((b, p), g) in bold.iter().zip(plain).zip(grown) {
            assert!((b - p - g).abs() < 1e-3, "{on}: {plain:?} thickened to {bold:?}, expected it to grow by {grown:?}");
        }
    }
}
