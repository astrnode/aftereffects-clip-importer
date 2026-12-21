use super::*;
use crate::Document;
use std::path::Path;

#[test]
fn reverses_the_camera_about_its_local_pivot() -> Result<()> {
    let pose = CameraPose {
        center: [25.0, 50.0],
        position: [100.0, 300.0],
        scale: [2.0, 2.0],
        rotation: 90.0,
    };
    let frame = CameraFrame::from_pose(0, pose)?;
    assert_eq!(frame.scale, [50.0, 50.0]);
    assert_eq!(frame.rotation, -90.0);
    assert!((frame.position[0] - -125.0).abs() < 1e-9);
    assert!((frame.position[1] - 100.0).abs() < 1e-9);
    let expected = [[200.0, 250.0], [200.0, 450.0], [0.0, 450.0], [0.0, 250.0]];
    for (corner, reference) in frame.outline([100, 100]).into_iter().zip(expected) {
        assert!((corner[0] - reference[0]).abs() < 1e-9);
        assert!((corner[1] - reference[1]).abs() < 1e-9);
    }
    Ok(())
}

#[test]
fn includes_the_off_canvas_region_revealed_by_the_camera() -> Result<()> {
    let mut snapshot = [0; 184];
    for (offset, value) in [(0, 120_u32), (4, 16), (8, 4), (32, 8), (36, 6)] {
        snapshot[offset..offset + 4].copy_from_slice(&value.to_be_bytes());
    }
    for (offset, value) in [
        (40, 1.5_f64),
        (48, 1.5),
        (64, 11.0),
        (72, 12.0),
        (80, 4.0),
        (88, 3.0),
    ] {
        snapshot[offset..offset + 8].copy_from_slice(&value.to_be_bytes());
    }
    let camera = Camera::read(1, &snapshot, None, [10, 10], 0..1, 24.0, &[])?;
    assert_eq!(camera.size, [8, 6]);
    assert_eq!(camera.artwork_viewport([10, 10])?.0, [0, 0, 18, 18]);
    Ok(())
}

#[test]
fn sample_camera_matches_native_placement() -> Result<()> {
    let source =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../clip_files/renderer-reference.clip");
    if !source.is_file() {
        return Ok(());
    }
    let document = Document::open(source, None)?;
    let camera = document.camera.as_ref().expect("sample camera");
    assert_eq!(camera.size, [1920, 1080]);
    assert_eq!(camera.fixed_offset, [-108.0, -1508.0]);
    assert_eq!(
        camera.artwork_viewport(document.metadata.canvas)?.0,
        [0, 0, 2136, 2844]
    );
    assert_eq!(camera.frames.len(), 33);
    for (frame, top) in [(0, 464.0), (11, 1411.0), (32, 1508.0)] {
        assert_eq!(
            document.camera_outline(frame).unwrap(),
            [
                [108.0 / 2136.0, top / 2844.0],
                [2028.0 / 2136.0, top / 2844.0],
                [2028.0 / 2136.0, (top + 1080.0) / 2844.0],
                [108.0 / 2136.0, (top + 1080.0) / 2844.0],
            ]
        );
    }
    assert!(document.camera_outline(-1).is_none());
    assert!(document.camera_outline(33).is_none());
    // Clip Studio's Object Tool reports positions to the nearest 0.1 pixel.
    for (frame, center_y) in [
        (0, 1004.0),
        (7, 1100.8),
        (9, 1609.9),
        (11, 1951.0),
        (16, 2018.2),
        (20, 2048.0),
        (32, 2048.0),
    ] {
        let sample = &camera.frames[frame];
        assert_eq!(sample.frame, frame as i32);
        assert_eq!(sample.position[0], -108.0);
        assert!(
            (540.0 - sample.position[1] - center_y).abs() < 0.05,
            "frame {frame}"
        );
        assert_eq!(sample.scale, [100.0, 100.0]);
        assert_eq!(sample.rotation, 0.0);
    }
    Ok(())
}

#[test]
fn drops_the_sampling_border_if_it_would_exceed_the_artwork_limit() -> Result<()> {
    let camera = Camera {
        layer_id: 1,
        size: [24, 20],
        fixed_offset: [0.0; 2],
        frames: Vec::new(),
        artwork_bounds: [-1.0, 0.0, 29_999.0, 20.0],
    };
    assert_eq!(camera.artwork_viewport([24, 20])?.0, [-1, 0, 29_999, 20]);
    Ok(())
}
