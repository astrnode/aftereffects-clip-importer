use crate::{
    container::{be32, field},
    pixels::{Image, Rect},
    render::composite,
};
use anyhow::{Context, Result, ensure};
use tiny_skia::{LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform};

pub(crate) fn draw(bytes: &[u8], box_from_origin: Rect, output: &mut Image) -> Result<()> {
    let mut map = Pixmap::new(output.width, output.height).context("Allocate vector canvas")?;
    let mut offset = 0;
    while offset < bytes.len() {
        let header = be32(bytes, offset)? as usize;
        let stride = be32(bytes, offset + 8)? as usize;
        let count = be32(bytes, offset + 16)? as usize;
        let flags = be32(bytes, offset + 20)?;
        let begin = offset
            .checked_add(header)
            .context("Invalid vector header.")?;
        let end = stride
            .checked_mul(count)
            .and_then(|length| begin.checked_add(length))
            .filter(|end| *end <= bytes.len())
            .context("Invalid vector record length.")?;
        ensure!(
            header >= 24 && stride >= 16,
            "Invalid CLIP vector record boundaries."
        );
        let record = &bytes[offset..end];
        offset = end;
        if flags & 0xD == 4 || count == 0 {
            continue;
        }
        ensure!(
            matches!(header, 88 | 92 | 96) && matches!(stride, 88 | 104 | 120),
            "Unsupported uncached vector stroke."
        );
        let radius_offset = match header {
            88 => 76,
            92 => 80,
            _ => 84,
        };
        let radius = f64::from_be_bytes(field(record, radius_offset)?) as f32;
        let opacity = f64::from_be_bytes(field(record, 64)?) as f32;
        ensure!(
            (0.0..=8192.0).contains(&radius) && (0.0..=1.0).contains(&opacity),
            "Invalid vector stroke style."
        );
        if radius == 0.0 || opacity == 0.0 {
            continue;
        }
        let mut points = Vec::with_capacity(count);
        for point in record[header..].chunks_exact(stride) {
            let xy = |index| -> Result<(f32, f32)> {
                let x = f64::from_be_bytes(field(point, index)?) as f32;
                let y = f64::from_be_bytes(field(point, index + 8)?) as f32;
                ensure!(x.abs() <= 1e7 && y.abs() <= 1e7, "Invalid vector point.");
                Ok((
                    x - box_from_origin.0[0] as f32,
                    y - box_from_origin.0[1] as f32,
                ))
            };
            let width = f32::from_be_bytes(field(point, 56)?);
            let alpha = f32::from_be_bytes(field(point, 60)?);
            ensure!(
                width.is_finite() && alpha.is_finite(),
                "Invalid vector point style."
            );
            points.push((
                xy(0)?,
                width.clamp(0.0, 256.0),
                alpha.clamp(0.0, 1.0),
                (88..stride)
                    .step_by(16)
                    .map(xy)
                    .collect::<Result<Vec<_>>>()?,
            ));
        }
        let paint = |alpha: f32| {
            let mut paint = Paint::default();
            paint.set_color_rgba8(
                record[40],
                record[44],
                record[48],
                (255.0 * alpha * opacity).round() as u8,
            );
            paint.anti_alias = true;
            paint
        };
        if count == 1 {
            let ((x, y), width, alpha, _) = &points[0];
            if let Some(dot) = PathBuilder::from_circle(*x, *y, radius * width) {
                map.fill_path(
                    &dot,
                    &paint(*alpha),
                    tiny_skia::FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
            continue;
        }
        let closed = flags & 0x100 != 0;
        if closed {
            points.push(points[0].clone());
        }
        for pair in points.windows(2) {
            let ((ax, ay), aw, ao, handles) = &pair[0];
            let ((bx, by), bw, bo, _) = &pair[1];
            let mut path = PathBuilder::new();
            path.move_to(*ax, *ay);
            match handles.as_slice() {
                [(cx, cy)] => path.quad_to(*cx, *cy, *bx, *by),
                [(cx, cy), (dx, dy)] => path.cubic_to(*cx, *cy, *dx, *dy, *bx, *by),
                _ => path.line_to(*bx, *by),
            }
            if let Some(path) = path.finish() {
                let stroke = Stroke {
                    width: radius * (aw + bw),
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    ..Default::default()
                };
                map.stroke_path(
                    &path,
                    &paint((ao + bo) / 2.0),
                    &stroke,
                    Transform::identity(),
                    None,
                );
            }
        }
    }
    for (pixel, stroke) in output.pixels_mut().zip(map.pixels()) {
        if stroke.alpha() != 0 {
            let stroke = stroke.demultiply();
            composite(
                pixel,
                &[stroke.red(), stroke.green(), stroke.blue(), stroke.alpha()],
                0,
                1.0,
            );
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "tests/vector.rs"]
mod tests;
