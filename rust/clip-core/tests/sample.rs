use clip_core::{Document, Renderer};
use std::{path::Path, sync::Arc};

#[test]
fn source_timing_and_transparency() -> anyhow::Result<()> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../clip_files/renderer-reference.clip");
    if !path.exists() {
        return Ok(());
    }
    let document = Arc::new(Document::open(path, None)?);
    assert_eq!(document.metadata.canvas, [2136, 2844]);
    let metadata = &document.metadata;
    assert_eq!(
        (metadata.start, metadata.end, metadata.current),
        (0, 33, 11)
    );
    assert_eq!(metadata.fps, 24.0);
    let track = metadata
        .tracks
        .iter()
        .find(|track| track.name == "B")
        .unwrap();
    let spans: Vec<_> = track
        .exposures
        .iter()
        .map(|span| (span.start, span.end))
        .collect();
    assert_eq!(
        spans,
        [
            (7, 10),
            (10, 12),
            (12, 14),
            (14, 16),
            (16, 19),
            (19, 22),
            (22, 25),
            (25, 28),
            (28, 31),
            (31, 33),
        ]
    );
    let first_cel = track.exposures[0].cel;
    let mut renderer = Renderer::new(document, false)?;
    let drawing = renderer.asset(first_cel)?;
    assert!(!drawing.is_empty());
    assert_eq!(drawing.rgba[3], 0);
    let paper = renderer.layer(18)?;
    assert!(paper.rgba.iter().all(|channel| *channel == 255));
    let eye_saver = renderer.layer(17)?;
    assert!(eye_saver.pixels().all(|pixel| pixel[3] == 68));

    Ok(())
}
