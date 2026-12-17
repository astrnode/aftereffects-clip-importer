use super::*;
use crate::pixels::Rect;
use std::path::Path;

fn document() -> Result<Document> {
    Document::open(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/synthetic-timeline.clip"),
        None,
    )
}

#[test]
fn composites_blend_modes_and_handles_a_transparent_source() {
    let front = [170, 230, 40, 255];
    for (mode, expected) in [
        (0, [170, 230, 40, 255]),
        (1, [85, 170, 40, 255]),
        (2, [57, 153, 13, 255]),
        (5, [0, 0, 45, 255]),
        (7, [170, 230, 85, 255]),
        (8, [198, 247, 112, 255]),
        (11, [255, 255, 125, 255]),
        (14, [113, 238, 27, 255]),
        (16, [142, 238, 27, 255]),
        (21, [85, 60, 45, 255]),
        (22, [142, 93, 98, 255]),
        (30, [170, 230, 40, 255]),
        (99, [170, 230, 40, 255]),
    ] {
        let mut backdrop = [85, 170, 85, 255];
        composite(&mut backdrop, &front, mode, 1.0);
        assert_eq!(backdrop, expected, "blend mode {mode}");
        composite(&mut backdrop, &front, mode, 0.0);
        assert_eq!(backdrop, expected);
    }
}

#[test]
fn draws_clipped_group_children_and_uses_cached_pixels_when_they_are_empty() -> Result<()> {
    let mut document = document()?;
    let group = document.layers.get_mut(&2).unwrap();
    group.bitmap = 1;
    group.opacity = 1.0;
    let layer = document.layers.get_mut(&3).unwrap();
    layer.visible = false;
    layer.blend = 99;
    document.layers.get_mut(&4).unwrap().clipped = true;
    let mut renderer = Renderer::new(Arc::new(document), false)?;
    assert_eq!(renderer.layer(2)?.pixels().next(), Some(&[30, 40, 70, 180]));

    let mut document = self::document()?;
    document.layers.get_mut(&2).unwrap().opacity = 1.0;
    document.layers.get_mut(&2).unwrap().blend = 30;
    document.layers.get_mut(&3).unwrap().blend = 99;
    document.layers.get_mut(&4).unwrap().clipped = true;
    let mut renderer = Renderer::new(Arc::new(document), false)?;
    let mut image = Image::blank([24, 20]);
    renderer.draw_children(&mut image, &[2])?;
    assert_eq!(image.pixels().next(), Some(&[87, 50, 60, 200]));
    assert!(
        renderer
            .warnings()
            .iter()
            .any(|warn| warn.contains("blend mode 99"))
    );
    Ok(())
}

#[test]
fn bounds_the_cache_and_explains_unavailable_layer_data() -> Result<()> {
    let mut document = document()?;
    document.mipmaps.insert(7, None);
    document.layers.get_mut(&3).unwrap().bitmap = 7;
    document.layers.get_mut(&3).unwrap().kind = 4096;
    let screen = document.offscreens.get_mut(&2).unwrap();
    screen.attribute.clear();
    let mut renderer = Renderer::for_viewport(Arc::new(document), Rect([0, 0, 16, 12]));
    renderer.cache_count = 1;
    assert!(renderer.asset(3)?.is_empty());
    assert!(
        renderer
            .warnings()
            .iter()
            .any(|warn| warn.contains("rendering data is unavailable"))
    );
    renderer.asset(4)?;
    assert_eq!(renderer.assets.keys().copied().collect::<Vec<_>>(), [4]);
    assert!(renderer.bitmap(47, [0; 2]).is_err());
    Ok(())
}

#[test]
fn a_group_without_visible_pixels_stays_transparent() -> Result<()> {
    let mut document = document()?;
    for id in [3, 4] {
        document.layers.get_mut(&id).unwrap().visible = false;
    }
    let mut renderer = Renderer::new(Arc::new(document), false)?;
    assert!(renderer.layer(2)?.is_empty());
    Ok(())
}

#[test]
fn invalid_offscreen_attributes_report_the_affected_drawing() -> Result<()> {
    let mut document = document()?;
    document.offscreens.get_mut(&1).unwrap().attribute = vec![1, 2, 3];
    let mut renderer = Renderer::new(Arc::new(document), false)?;
    assert!(
        matches!(renderer.layer(3), Err(error) if format!("{error:#}").contains("Decode layer 01"))
    );
    Ok(())
}
