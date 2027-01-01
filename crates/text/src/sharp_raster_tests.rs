//! Sharp type: the standard raster stays as it is, and what the grid-fitted one
//! ([`crate::grid_fit`]) changes.

use photocraft_color::PixelFormat;
use photocraft_doc::TextLayer;
use photocraft_doc::text::{AntiAlias, CharStyle, TextRun};
use photocraft_geom::Affine;

use crate::TextEngine;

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

/// FNV-1a of the rectangle and the 8-bit pixels of `layer`.
fn fingerprint(layer: &TextLayer) -> u64 {
    let (_, r) = TextEngine::new().render(layer, 72.0, PixelFormat::RGBA8);
    let rect = [r.rect.x0, r.rect.y0, r.rect.x1, r.rect.y1].into_iter().flat_map(i32::to_le_bytes);
    let pixels = r.surface.read_region(r.rect).into_iter().map(|v| (v * 255.0).round() as u8);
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
