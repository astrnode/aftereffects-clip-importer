use super::*;

fn stroke(header: usize, stride: usize, count: usize, flags: u32, radius: f64) -> Vec<u8> {
    let mut data = vec![0; header + stride * count];
    for (offset, value) in [
        (0, header as u32),
        (8, stride as u32),
        (16, count as u32),
        (20, flags),
    ] {
        data[offset..offset + 4].copy_from_slice(&value.to_be_bytes());
    }
    data[40] = 200;
    data[64..72].copy_from_slice(&1_f64.to_be_bytes());
    data[header - 12..header - 4].copy_from_slice(&radius.to_be_bytes());
    for (index, point) in data[header..].chunks_mut(stride).enumerate() {
        point[..8].copy_from_slice(&(4_f64 + 8.0 * index as f64).to_be_bytes());
        point[8..16].copy_from_slice(&6_f64.to_be_bytes());
        point[56..60].copy_from_slice(&1_f32.to_be_bytes());
        point[60..64].copy_from_slice(&1_f32.to_be_bytes());
        for (index, handle) in point[88..].chunks_mut(16).enumerate() {
            handle[..8].copy_from_slice(&(6_f64 + 4.0 * index as f64).to_be_bytes());
            handle[8..16].copy_from_slice(&3_f64.to_be_bytes());
        }
    }
    data
}

#[test]
fn draws_dots_quadratic_and_closed_cubic_strokes() -> Result<()> {
    for record in [
        stroke(88, 88, 1, 0, 2.0),
        stroke(92, 104, 2, 0, 2.0),
        stroke(96, 120, 2, 0x100, 2.0),
    ] {
        let mut output = Image::blank([16, 16]);
        draw(&record, Rect([0, 0, 16, 16]), &mut output)?;
        assert!(output.pixels().any(|pixel| pixel[0] == 200 && pixel[3] > 0));
    }
    Ok(())
}

#[test]
fn skips_empty_hidden_and_zero_radius_records() -> Result<()> {
    let output = &mut Image::blank([16, 16]);
    let records = [
        stroke(88, 88, 0, 0, 2.0),
        stroke(88, 88, 1, 4, 2.0),
        stroke(88, 88, 1, 0, 0.0),
    ];
    for record in records {
        draw(&record, Rect([0, 0, 16, 16]), output)?;
        assert!(output.is_empty());
    }
    Ok(())
}
