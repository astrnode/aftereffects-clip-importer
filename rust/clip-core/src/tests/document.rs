use super::*;

#[test]
fn reads_metadata_values_across_sqlite_storage_types() {
    let row = RowData(HashMap::from([
        ("real".to_owned(), Value::Real(12.5)),
        ("text".to_owned(), Value::Text("Fallback".to_owned())),
        ("uuid".to_owned(), Value::Blob((0..16).collect())),
    ]));
    assert_eq!(row.int("real"), 12);
    assert_eq!(row.number("real"), 12.5);
    assert_eq!(row.bytes("text"), b"Fallback");
    assert_eq!(row.uuid("uuid"), "000102030405060708090a0b0c0d0e0f");
    assert_eq!(row.text("int", "Untitled"), "Untitled");
}

#[test]
fn reports_parent_folder_effects_and_combines_adjacent_exposures() -> Result<()> {
    let layers = Index::from([
        (
            1,
            Layer::from(&RowData(HashMap::from([(
                "LayerVisibility".to_owned(),
                Value::Integer(1),
            )]))),
        ),
        (
            2,
            Layer::from(&RowData(HashMap::from([
                ("LayerVisibility".to_owned(), Value::Integer(1)),
                ("LayerComposite".to_owned(), Value::Integer(8)),
                ("LayerName".to_owned(), Value::Text("Parent".to_owned())),
            ]))),
        ),
        (
            3,
            Layer::from(&RowData(HashMap::from([(
                "LayerVisibility".to_owned(),
                Value::Integer(1),
            )]))),
        ),
    ]);
    let children = Index::from([(1, vec![2]), (2, vec![3]), (3, Vec::new())]);
    let root =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/synthetic-timeline.clip");
    let document = Document::open(root, None)?;
    let reference: Vec<u8> = document.container.with_database(|db| {
        Ok(db.query_row(
            "SELECT TrackActionMixer FROM Track WHERE MainId = 1",
            [],
            |row| row.get(0),
        )?)
    })?;
    let action = read_actions(&document.container, &reference, reference.len())?.0;
    let actions = Index::from([(3, action)]);
    let mut tracks = Tracks {
        start: 0,
        end: 6,
        fps: 24.0,
        layers: &layers,
        children: &children,
        actions: &actions,
        tracks: Vec::new(),
        warnings: BTreeSet::new(),
    };
    tracks.add(1, &mut Vec::new(), true, 1.0);
    assert!(
        tracks
            .warnings
            .contains("Parent: effects on a parent folder are omitted.")
    );
    assert_eq!(tracks.tracks.len(), 1);
    assert_eq!(tracks.tracks[0].exposures.len(), 1);
    assert_eq!(
        (
            tracks.tracks[0].exposures[0].start,
            tracks.tracks[0].exposures[0].end
        ),
        (0, 6)
    );
    Ok(())
}

#[test]
fn detached_layer_path_contains_the_layer_name() -> Result<()> {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/synthetic-timeline.clip");
    let mut document = Document::open(path, None)?;
    assert_eq!(document.layer_path(3), ["A", "01"]);
    document.parents.remove(&3);
    assert_eq!(document.layer_path(3), ["01"]);
    Ok(())
}
