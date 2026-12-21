use super::*;

fn attributes(encoding: [u32; 3], initial: Option<[u8; 4]>) -> [u8; 160] {
    let mut attribute = [0; 160];
    for (offset, value) in [
        (0, 16_u32),
        (4, 54),
        (8, 42),
        (12, 48),
        (38, 2),
        (42, 2),
        (46, 1),
        (50, 1),
        (54, encoding[0]),
        (62, encoding[1]),
        (66, encoding[2]),
    ] {
        attribute[offset..offset + 4].copy_from_slice(&value.to_be_bytes());
    }
    attribute[20..38].copy_from_slice(b"\0P\0a\0r\0a\0m\0e\0t\0e\0r");
    attribute[74..92].copy_from_slice(b"\0I\0n\0i\0t\0C\0o\0l\0o\0r");
    if let Some(color) = initial {
        attribute[99] = 1;
        attribute[100..104].copy_from_slice(&color);
    }
    attribute
}

#[test]
fn reads_grayscale_masks_and_bit_planes() -> Result<()> {
    let mask = TileFormat::read(&attributes([1, 0, 1], None))?;
    assert_eq!(mask.decoded_size()?, PLANE);
    assert_eq!(mask.rgba(&[211], 0), [0, 0, 0, 211]);
    let grey = TileFormat::read(&attributes([17, 1, 2], None))?;
    let mut tile = vec![42; grey.decoded_size()?];
    tile[PLANE] = 17;
    assert_eq!(grey.rgba(&tile, 0), [17, 17, 17, 42]);
    let binary = TileFormat::read(&attributes([17, 1, 1], None))?;
    let mut tile = vec![0; binary.decoded_size()?];
    tile[0] = 0b1100_0000;
    tile[PLANE / 8] = 0b1010_0000;
    assert_eq!(binary.rgba(&tile, 0), [255, 255, 255, 255]);
    assert_eq!(binary.rgba(&tile, 1), [0, 0, 0, 255]);
    assert_eq!(binary.rgba(&tile, 2), [255, 255, 255, 0]);
    let unknown = TileFormat::read(&attributes([55, 1, 3], None))?;
    assert!(unknown.decoded_size().is_err());
    Ok(())
}

#[test]
fn fills_only_the_viewport_intersection_with_the_initial_color() -> Result<()> {
    let alpha = attributes([1, 0, 1], Some([120, 20, 30, 40]));
    let tile = decode(&alpha, None, Rect([-1, -1, 3, 3]))?;
    assert_eq!(
        tile.pixels()
            .filter(|pixel| **pixel == [0, 0, 0, 120])
            .count(),
        4
    );
    assert_eq!(tile.pixels().filter(|pixel| **pixel == [0; 4]).count(), 12);
    assert!(decode(&alpha, None, Rect([3, 3, 5, 5]))?.is_empty());
    let color = attributes([33, 4, 5], Some([120, 20, 30, 40]));
    assert_eq!(
        decode(&color, None, Rect([1, 1, 2, 2]))?.pixels().next(),
        Some(&[120, 20, 30, 40])
    );
    Ok(())
}

#[test]
fn paper_outside_the_viewport_remains_transparent() {
    let paper = Image::solid([255; 4], [24, 20], Rect([30, 30, 40, 40]));
    assert_eq!((paper.width, paper.height), (10, 10));
    assert!(paper.is_empty());
}
