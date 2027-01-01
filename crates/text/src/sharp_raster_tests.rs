//! Sharp type: the standard raster stays as it is, and what the grid-fitted one
//! ([`crate::grid_fit`]) changes.

use photocraft_color::PixelFormat;
use photocraft_doc::TextLayer;
use photocraft_doc::text::{AntiAlias, CharStyle, TextRun};
use photocraft_geom::Affine;
use skrifa::MetadataProvider;
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};

use crate::grid_fit::Hinter;
use crate::raster::Xform;
use crate::render::PathEl;
use crate::{Rendered, TextEngine, TextLayout, grid_fit, render};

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

/// Turned type is not hinted, so only the coverage curve tells the two rasters apart there.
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

/// The on- and off-curve points of an outline, as skrifa draws it.
#[derive(Default)]
struct Points(Vec<(f32, f32)>);

impl OutlinePen for Points {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.push((x, y));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.push((x, y));
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.0.extend([(cx, cy), (x, y)]);
    }
    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        self.0.extend([(ax, ay), (bx, by), (x, y)]);
    }
    fn close(&mut self) {}
}

#[test]
fn hinting_moves_points_up_and_down_only() {
    let layer = sharp("Hamburgefonstiv", style(13.7), [1.0, 0.0, 0.0, 1.0, 20.3, 48.3]);
    let mut layout = TextEngine::new().layout(&layer, 72.0);
    layout.grid_fit = true;
    let hinter = Hinter::new(&layout, &layer.transform, AntiAlias::Sharp, None).unwrap();
    let mut moved = 0;
    for g in &layout.glyphs {
        let at = Xform([1.0, 0.0, 0.0, -1.0, f64::from(g.x), f64::from(g.y)]);
        let fit = hinter.fit(g, &at).unwrap();
        assert_eq!(fit.glyph.0[4], at.0[4], "the glyph keeps its place on the line");
        let face = &layout.faces[g.face as usize];
        let font = skrifa::FontRef::from_index(face.font.data.as_ref(), face.font.index).unwrap();
        let outline = font.outline_glyphs().get(skrifa::GlyphId::new(g.id)).unwrap();
        let (mut hinted, mut plain) = (Points::default(), Points::default());
        outline.draw(DrawSettings::hinted(fit.instance, false), &mut hinted).unwrap();
        outline.draw(DrawSettings::unhinted(Size::new(face.size_px), LocationRef::default()), &mut plain).unwrap();
        assert_eq!(hinted.0.len(), plain.0.len());
        for (h, p) in hinted.0.iter().zip(&plain.0) {
            // The hinter works in 1/64 pixels; points between two others round once more.
            assert!((h.0 - p.0).abs() <= 1.0 / 32.0, "{p:?} moved sideways to {h:?}");
            moved += usize::from((h.1 - p.1).abs() > 0.1);
        }
    }
    assert!(moved > 0, "the program fitted nothing");
}

#[test]
fn hinted_type_is_drawn_from_a_whole_pixel_baseline() {
    let at = |y: f64| draw(&sharp("Hagp", style(21.0), [1.0, 0.0, 0.0, 1.0, 20.3, y]), true);
    let (off, on) = (at(648.497), at(649.0));
    assert_eq!(off.rect, on.rect);
    assert_eq!(pixels(&off), pixels(&on));
}

/// `font` with its TrueType programs renamed away and none declared for its glyphs.
fn without_programs(font: &[u8]) -> Vec<u8> {
    let mut font = font.to_vec();
    let tables = usize::from(u16::from_be_bytes([font[4], font[5]]));
    for record in (0..tables).map(|i| 12 + 16 * i) {
        match &font[record..record + 4] {
            // The names keep the directory in order.
            b"fpgm" => font[record + 3] = b'n',
            b"prep" => font[record + 3] = b'q',
            b"maxp" => {
                let at = u32::from_be_bytes([font[record + 8], font[record + 9], font[record + 10], font[record + 11]]) as usize;
                // maxSizeOfInstructions
                font[at + 26..at + 28].fill(0);
            }
            _ => {}
        }
    }
    font
}

#[test]
fn a_font_without_a_program_is_not_hinted() {
    let layer = sharp("Hagp", style(21.0), [1.0, 0.0, 0.0, 1.0, 20.3, 48.3]);
    let mut layout = TextEngine::new().layout(&layer, 72.0);
    let render = |l: &TextLayout, antialias| render::rasterize(l, &layer.transform, PixelFormat::RGBA8, antialias);
    // Unhinted Sharp type is the covered area, as Smooth draws it.
    let unhinted = pixels(&render(&layout, AntiAlias::Smooth));
    layout.grid_fit = true;
    assert_ne!(pixels(&render(&layout, AntiAlias::Sharp)), unhinted, "Inter has a program");
    for face in &mut layout.faces {
        let bare = without_programs(face.font.data.as_ref());
        face.font = parley::FontData::new(parley::fontique::Blob::new(std::sync::Arc::new(bare)), 0);
    }
    assert!(Hinter::new(&layout, &layer.transform, AntiAlias::Sharp, None).is_none());
    assert_eq!(pixels(&render(&layout, AntiAlias::Sharp)), unhinted);
}
