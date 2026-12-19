use crate::{
    CameraSnapshot, CameraView, CapturePreset, RenderConfig, RenderScene, Result, WireScope,
    camera::corners, failed,
};
use polykeel_core::{DVec2, DVec3, OverlayDto};
use tiny_skia::{
    Color, FillRule, LineCap, Paint, PathBuilder, Pixmap, PixmapMut, Rect, Stroke, Transform,
};

type Rgba = [f32; 4];
const GOLD: Rgba = [1., 0.69, 0.125, 1.];
const INK: Rgba = [0.055, 0.08, 0.13, 0.88];
const WHITE: Rgba = [0.94, 0.96, 1., 1.];

fn paint(c: Rgba) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color(Color::from_rgba(c[0], c[1], c[2], c[3]).unwrap_or(Color::WHITE));
    paint
}

fn rect(p: &mut PixmapMut, x: f32, y: f32, w: f32, h: f32, c: Rgba) {
    if let Some(r) = Rect::from_xywh(x, y, w, h) {
        p.fill_rect(r, &paint(c), Transform::identity(), None);
    }
}

fn line(p: &mut Pixmap, a: DVec2, b: DVec2, width: f32, c: Rgba) {
    let mut path = PathBuilder::new();
    path.move_to(a.x as f32, a.y as f32);
    path.line_to(b.x as f32, b.y as f32);
    if let Some(path) = path.finish() {
        let style = Stroke {
            width,
            line_cap: LineCap::Round,
            ..Default::default()
        };
        p.stroke_path(&path, &paint(c), &style, Transform::identity(), None);
    }
}

fn point(p: &mut Pixmap, view: &CameraView, pos: DVec3, c: Rgba) {
    if let Some(at) = view.project(pos) {
        for (radius, color) in [(6., INK), (4.5, c), (1.8, WHITE)] {
            if let Some(path) = PathBuilder::from_circle(at.x as f32, at.y as f32, radius) {
                p.fill_path(
                    &path,
                    &paint(color),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
        }
    }
}

// Small numeric labels keep the scale legible without requiring a system font.
fn scale_label(p: &mut PixmapMut, mut x: f32, y: f32, text: &str) {
    for c in text.chars() {
        let rows = match c {
            '0' => [7, 5, 5, 5, 7],
            '1' => [2, 6, 2, 2, 7],
            '2' => [7, 1, 7, 4, 7],
            '3' => [7, 1, 7, 1, 7],
            '4' => [5, 5, 7, 1, 1],
            '5' => [7, 4, 7, 1, 7],
            '6' => [7, 4, 7, 5, 7],
            '7' => [7, 1, 2, 2, 2],
            '8' => [7, 5, 7, 5, 7],
            '9' => [7, 5, 7, 1, 7],
            '.' => [0, 0, 0, 0, 2],
            'm' => [0, 0, 31, 21, 21],
            _ => [0; 5],
        };
        for (i, row) in rows.into_iter().enumerate() {
            for j in 0..5 {
                if row & (1 << j) != 0 {
                    rect(
                        p,
                        x + 2. * (2. - j as f32),
                        y + i as f32 * 2.,
                        2.,
                        2.,
                        WHITE,
                    );
                }
            }
        }
        x += 8.;
    }
}

fn ruler(p: &mut PixmapMut, view: &CameraView) {
    // At the target plane, also for the 3/4 perspective tile.
    let ppm = view.viewport[3] as f64 / view.frame_height();
    let max_m = 128. / ppm;
    let step = 10_f64.powf(max_m.log10().floor());
    let meters = [5., 2., 1.]
        .into_iter()
        .map(|n| n * step)
        .find(|&n| n <= max_m)
        .unwrap_or(step);
    let width = (meters * ppm).round() as f32;
    let label = format!("{meters} m");
    let y = view.viewport[3] as f32 - 24.;
    rect(
        p,
        12.,
        y - 14.,
        width + 34. + 8. * label.len() as f32,
        26.,
        INK,
    );
    rect(p, 22., y + 3., width, 1., WHITE);
    for i in 0..=10 {
        let h = if i % 5 == 0 { 10. } else { 5. };
        rect(
            p,
            22. + (width * i as f32 / 10.).round(),
            y + 3. - h,
            1.,
            h,
            WHITE,
        );
    }
    scale_label(p, 34. + width, y - 6., &label);
}

fn caption(
    p: &mut Pixmap,
    font: Option<&fontdue::Font>,
    pos: DVec2,
    text: &str,
    c: Rgba,
    warnings: &mut Vec<String>,
) {
    let Some(font) = font else {
        let warning = "set_font is required for text overlays";
        if !warnings.iter().any(|w| w == warning) {
            warnings.push(warning.into());
        }
        return;
    };
    let mut x = pos.x as f32;
    for ch in text.chars() {
        let (m, bitmap) = font.rasterize(ch, 15.);
        for (i, &alpha) in bitmap.iter().enumerate().filter(|(_, a)| **a > 0) {
            let dx = x.round() + m.xmin as f32 + (i % m.width) as f32;
            let dy = pos.y as f32 + 15. - m.ymin as f32 - m.height as f32 + (i / m.width) as f32;
            rect(
                &mut p.as_mut(),
                dx,
                dy,
                1.,
                1.,
                [c[0], c[1], c[2], c[3] * alpha as f32 / 255.],
            );
        }
        x += m.advance_width;
    }
}

pub(crate) fn draw(
    pixels: &mut [u8],
    scene: &RenderScene,
    cfg: &RenderConfig,
    snapshot: &CameraSnapshot,
    font: Option<&fontdue::Font>,
    warnings: &mut Vec<String>,
) -> Result<()> {
    let sheet = cfg.preset == CapturePreset::Sheet4;
    let showcase = cfg.preset == CapturePreset::Showcase1080;
    if !sheet
        && scene.overlays.is_empty()
        && cfg.highlight_vertices.is_empty()
        && cfg.highlight_edges.is_empty()
    {
        return Ok(());
    }
    let (width, height) = cfg.preset.dimensions();
    let mut out = PixmapMut::from_bytes(pixels, width, height)
        .ok_or_else(|| failed("invalid RGBA buffer"))?;
    for view in &snapshot.views {
        let [x, y, w, h] = view.viewport;
        let mut p = Pixmap::new(w, h).ok_or_else(|| failed("overlay size"))?;
        let segment = |p: &mut Pixmap, a, b, width, c| {
            if let (Some(a), Some(b)) = (view.project(a), view.project(b)) {
                line(p, a, b, width, c);
            }
        };
        for item in &scene.overlays {
            match item {
                OverlayDto::Point { position, color } => point(&mut p, view, *position, *color),
                OverlayDto::Line { start, end, color } => segment(&mut p, *start, *end, 2., *color),
                OverlayDto::Box { bounds, color } => {
                    let pts = corners(*bounds);
                    for i in 0..8 {
                        for bit in [1, 2, 4] {
                            if i & bit == 0 {
                                segment(&mut p, pts[i], pts[i | bit], 1.6, *color);
                            }
                        }
                    }
                }
                OverlayDto::Text {
                    position,
                    text,
                    color,
                } if !showcase => caption(&mut p, font, *position, text, *color, warnings),
                OverlayDto::Label {
                    anchor,
                    text,
                    color,
                } if !showcase => {
                    if let Some(at) = view.project(*anchor) {
                        point(&mut p, view, *anchor, *color);
                        caption(
                            &mut p,
                            font,
                            at + DVec2::new(9., -19.),
                            text,
                            *color,
                            warnings,
                        );
                    }
                }
                _ => {}
            }
        }
        if cfg.wire.scope != WireScope::Selected || !cfg.show_wire() {
            for &(a, b) in &cfg.highlight_edges {
                segment(&mut p, a, b, 4.5, INK);
                segment(&mut p, a, b, 2.5, GOLD);
            }
        }
        for &v in &cfg.highlight_vertices {
            point(&mut p, view, v, GOLD);
        }
        if sheet {
            ruler(&mut p.as_mut(), view);
        }
        out.draw_pixmap(
            x as i32,
            y as i32,
            p.as_ref(),
            &Default::default(),
            Transform::identity(),
            None,
        );
    }
    if sheet {
        rect(&mut out, 511., 0., 2., 1024., INK);
        rect(&mut out, 0., 511., 1024., 2., INK);
    }
    Ok(())
}
