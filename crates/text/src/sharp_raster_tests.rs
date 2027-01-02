//! Sharp type: the standard raster stays as it is, and what the grid-fitted one
//! ([`crate::grid_fit`]) changes.

use photocraft_color::PixelFormat;
use photocraft_doc::TextLayer;
use photocraft_doc::text::{AntiAlias, CharStyle, ParagraphRun, ParagraphStyle, TextAlign, TextRun, TextShape};
use photocraft_geom::Affine;
use skrifa::MetadataProvider;
use skrifa::instance::LocationRef;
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
    if grid_fit::enabled() {
        return; // The pins are of the raster without the switch.
    }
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
fn grid_fitted_faux_italic_leans_ten_degrees() {
    let upright = points("Hp", style(100.0), true);
    for (on, slant) in [(true, 10f64.to_radians().tan()), (false, 12f64.to_radians().tan())] {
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
        let pen = (fit.glyph.0[4] + 20.3) * 4.0;
        assert!((pen - pen.round()).abs() < 1e-6 && (fit.glyph.0[4] - at.0[4]).abs() <= 0.125 + 1e-6, "small type is placed on quarter pixels");
        let face = &layout.faces[g.face as usize];
        let font = skrifa::FontRef::from_index(face.font.data.as_ref(), face.font.index).unwrap();
        let outline = font.outline_glyphs().get(skrifa::GlyphId::new(g.id)).unwrap();
        let (mut hinted, mut plain) = (Points::default(), Points::default());
        let instance = fit.instance.unwrap();
        outline.draw(DrawSettings::hinted(instance, false), &mut hinted).unwrap();
        outline.draw(DrawSettings::unhinted(instance.size(), LocationRef::default()), &mut plain).unwrap();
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
fn grid_fitted_opacity_has_sixteen_levels() {
    for style in [style(13.7), style(40.0), CharStyle { faux_bold: true, faux_italic: true, ..style(27.0) }] {
        let r = draw(&sharp("Hamburgefonstiv", style, [1.0, 0.0, 0.0, 1.0, 20.3, 48.3]), true);
        let alpha: Vec<f32> = pixels(&r).chunks(4).map(|p| p[3] * 15.0).collect();
        assert!(alpha.iter().all(|a| (a - a.round()).abs() < 1e-4));
        assert!(alpha.iter().any(|a| *a > 14.5) && alpha.iter().any(|a| *a > 0.5 && *a < 14.5));
    }
}

/// Faux bold repeats samples: every pixel keeps at least the opacity it had.
#[test]
fn grid_fitted_faux_bold_covers_the_plain_glyph() {
    for size in [14.0, 27.0, 42.0, 72.0] {
        let at = [1.0, 0.0, 0.0, 1.0, 20.0, 90.0];
        let plain = draw(&sharp("H", style(size), at), true);
        let bold = draw(&sharp("H", CharStyle { faux_bold: true, ..style(size) }, at), true);
        let (p, b) = (plain.surface.read_region(plain.rect), bold.surface.read_region(plain.rect));
        assert!(p.chunks(4).zip(b.chunks(4)).all(|(p, b)| b[3] >= p[3]), "{size}");
        assert!(bold.rect.x1 >= plain.rect.x1 && bold.rect.y1 >= plain.rect.y1 && bold.rect.x0 == plain.rect.x0, "{size}");
    }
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
    layout.grid_fit = true;
    let hinted = |l: &TextLayout| {
        let hinter = Hinter::new(l, &layer.transform, AntiAlias::Sharp, None).unwrap();
        l.glyphs.iter().filter(|g| hinter.fit(g, &Xform([1.0, 0.0, 0.0, -1.0, 0.0, 0.0])).unwrap().instance.is_some()).count()
    };
    assert_eq!(hinted(&layout), 4, "Inter has a program");
    for face in &mut layout.faces {
        let bare = without_programs(face.font.data.as_ref());
        face.font = parley::FontData::new(parley::fontique::Blob::new(std::sync::Arc::new(bare)), 0);
    }
    assert_eq!(hinted(&layout), 0);
}

/// How far right of where its text's width puts it a right-aligned first line starts.
fn right_aligned_shift(text: &str, style: CharStyle, world_ready_composer: bool, box_width: Option<f32>) -> f32 {
    let paragraph = ParagraphStyle { align: TextAlign::Right, world_ready_composer, ..Default::default() };
    let mut layer = sharp(text, style, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    layer.paragraphs = vec![ParagraphRun { len: text.len(), style: paragraph }];
    if let Some(width) = box_width {
        layer.shape = TextShape::Box { x: 0.0, y: 0.0, width, height: 200.0 };
    }
    let layout = TextEngine::new().layout(&layer, 72.0);
    layout.lines[0].x1 - box_width.unwrap_or(0.0)
}

/// Tracking 200 at 40 px is 8 px a character. Run with the switch on as well as off.
#[test]
fn aligned_lines_leave_out_the_last_tracking() {
    let tracked = CharStyle { tracking: 200.0, ..style(40.0) };
    let narrow = CharStyle { horizontal_scale: 0.5, ..tracked.clone() };
    let space = right_aligned_shift("Hoop ", style(40.0), false, None).abs();
    let on = grid_fit::enabled();
    assert_eq!(on, space > 5.0, "point text counts the space that ends the line: {space}");
    for (text, style, world_ready, width, shift) in [
        ("Hoop", &tracked, false, None, 8.0),
        ("Hoop", &tracked, true, None, 8.0),
        ("Hoop", &narrow, false, None, 4.0),
        ("Hoop", &narrow, true, None, 4.0),
        ("Hoop", &tracked, false, Some(300.0), 8.0),
        ("Hoop", &tracked, true, Some(300.0), 8.0),
        ("Hoop  ", &tracked, false, None, -2.0 * space - 8.0),
        ("Hoop  ", &tracked, true, None, -2.0 * space - 8.0),
        ("Hoop  ", &tracked, false, Some(300.0), 8.0),
    ] {
        let got = right_aligned_shift(text, style.clone(), world_ready, width);
        let want = if on { shift } else { 0.0 };
        assert!((got - want).abs() < 0.01, "{text:?}, world-ready {world_ready}, box {width:?}: {got}, not {want}");
    }
}

/// The line lies halfway between the font's underline and the bottom of its bounding box, and
/// follows the vertical scale. Run with the switch on as well as off.
#[test]
fn underlines_lie_between_the_fonts_own_and_its_lowest_point() {
    use skrifa::raw::TableProvider;
    let mut eng = crate::TextEngine::new();
    let line = |eng: &mut crate::TextEngine, vertical_scale| {
        let st = CharStyle { underline: true, vertical_scale, ..style(100.0) };
        let layout = eng.layout(&sharp("Hoop", st, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]), 72.0);
        let face = &layout.faces[0];
        let font = skrifa::FontRef::from_index(face.font.data.as_ref(), face.font.index).unwrap();
        let (head, post) = (font.head().unwrap(), font.post().unwrap());
        let em = 100.0 / f32::from(head.units_per_em());
        let (own, size) = (-f32::from(post.underline_position().to_i16()) * em, f32::from(post.underline_thickness().to_i16()) * em);
        let d = layout.decorations[0];
        let baseline = layout.glyphs[0].y;
        (d.y0 - baseline, d.y1 - d.y0, (own - f32::from(head.y_min()) * em - size) / 2.0, size)
    };
    let (top, height, want, size) = line(&mut eng, 1.0);
    let (tall_top, tall_height, ..) = line(&mut eng, 1.5);
    if grid_fit::enabled() {
        assert!((top - want).abs() < 0.01 && (height - size).abs() < 0.01, "{top}, not {want}; {height}, not {size}");
        assert!((tall_top - 1.5 * want).abs() < 0.01 && (tall_height - 1.5 * size).abs() < 0.01);
    } else {
        assert!((tall_top - top).abs() < 0.01 && (tall_height - height).abs() < 0.01);
    }
}

#[test]
fn only_all_capitals_take_the_capital_spacing() {
    use photocraft_doc::text::{Caps, FontFeature};
    let spaced = |caps, features: &[(&str, u16)]| {
        let features = features.iter().map(|&(tag, value)| FontFeature { tag: tag.into(), value }).collect();
        let mut style = CharStyle { caps, features, ..style(40.0) };
        crate::layout::space_capitals(&mut style);
        style.features.iter().map(|f| (f.tag.clone(), f.value)).collect::<Vec<_>>()
    };
    assert_eq!(spaced(Caps::AllCaps, &[]), [("cpsp".to_string(), 1)]);
    assert_eq!(spaced(Caps::AllCaps, &[("cpsp", 0)]), [("cpsp".to_string(), 0)]);
    assert!(spaced(Caps::Normal, &[]).is_empty() && spaced(Caps::SmallCaps, &[]).is_empty());
}
