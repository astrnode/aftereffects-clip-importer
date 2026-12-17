use super::*;
use flate2::{Compression, write::ZlibEncoder};
use std::{io::Write, path::Path};

const CAMERA_MIXER: &[u8] = include_bytes!("../../../../tests/fixtures/synthetic-camera.mixer");

fn document_container() -> Result<Container> {
    Container::open(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/synthetic-timeline.clip"),
    )
}

fn mixer_with_body(body: &[u8]) -> Vec<u8> {
    let mut mixer = b"cmt 0100binc".to_vec();
    mixer.extend_from_slice(&crc32fast::hash(body).to_le_bytes());
    mixer.extend_from_slice(body);
    mixer
}

fn node(name: &'static str, value: Value, children: Vec<Node<'static>>) -> Node<'static> {
    Node {
        name,
        value,
        children,
        properties: HashMap::new(),
    }
}

#[test]
fn reads_numeric_values_and_skips_unconsumed_fields() -> Result<()> {
    for (kind, bytes, expected) in [
        ("Byte", vec![255], 255.0),
        ("SByte", vec![255], -1.0),
        ("UInt16", 60_000_u16.to_le_bytes().to_vec(), 60_000.0),
        ("Int16", (-120_i16).to_le_bytes().to_vec(), -120.0),
        ("Int32", (-40_000_i32).to_le_bytes().to_vec(), -40_000.0),
        (
            "UInt32",
            3_000_000_000_u32.to_le_bytes().to_vec(),
            3_000_000_000.0,
        ),
        ("Single", 0.25_f32.to_le_bytes().to_vec(), 0.25),
        ("Double", 0.25_f64.to_le_bytes().to_vec(), 0.25),
    ] {
        let mut reader = Mixer {
            data: &bytes,
            position: 0,
            strings: Vec::new(),
            revision_has_offsets: false,
        };
        assert_eq!(reader.number(kind)?, expected);
        assert_eq!(reader.position, bytes.len());
        assert!(reader.number("String").is_err());
    }

    let strings = ["Ignored", "Matrix44", "Byte[]"];
    let mut encoded = vec![];
    for (kind, payload) in [(1_u32, vec![0; 64]), (2, vec![2, 0, 0, 0, 3, 5])] {
        encoded.clear();
        encoded.extend_from_slice(&0_u32.to_le_bytes());
        encoded.extend_from_slice(&kind.to_le_bytes());
        encoded.extend(&payload);
        encoded.extend_from_slice(&0_u64.to_le_bytes());
        let mut mixer = Mixer {
            data: &encoded,
            position: 0,
            strings: strings.to_vec(),
            revision_has_offsets: false,
        };
        let node = mixer.node(0)?;
        assert_eq!(node.name, "Ignored");
        assert!(matches!(node.value, Value::None));
    }

    for (name, size) in [
        ("Byte", 1),
        ("UInt16", 2),
        ("String", 4),
        ("Float2", 8),
        ("Float3", 12),
        ("Quat", 16),
        ("Double3", 24),
        ("Matrix44", 64),
    ] {
        assert_eq!(value_size(name)?, size);
    }
    assert!(value_size("Unsupported").is_err());
    Ok(())
}

#[test]
fn accepts_compressed_mixers_and_rejects_missing_or_bad_checksums() -> Result<()> {
    let container = document_container()?;
    assert!(read_actions(&container, b"", 0)?.0.is_empty());
    assert!(read_camera_actions(&container, b"", 0)?.is_empty());
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(CAMERA_MIXER)?;
    let compressed = encoder.finish()?;
    let mut wrapped = (compressed.len() as u32).to_le_bytes().to_vec();
    wrapped.extend_from_slice(&compressed);
    let actions = read_camera_actions(&container, &wrapped, CAMERA_MIXER.len())?;
    assert_eq!(actions.len(), 1);
    assert!(matches!(
        mixer_bytes(&container, b"missing", 10),
        Err(error) if error.to_string().contains("Missing CLIP action mixer")
    ));
    let mut bad = CAMERA_MIXER.to_vec();
    bad[12] ^= 1;
    assert!(Mixer::new(&bad).is_err());
    assert!(mixer_tree(&mixer_with_body(&0_u32.to_le_bytes())).is_err());
    Ok(())
}

#[test]
fn reports_missing_camera_properties_and_unsupported_interpolation() {
    let clip = node(
        "ActionNodeClip",
        Value::None,
        vec![
            node(
                "TimeClip",
                Value::None,
                vec![node("Start", Value::None, Vec::new())],
            ),
            node("MotionClip", Value::None, Vec::new()),
        ],
    );
    assert!(clip_bounds(&clip).is_err());
    let mut key = node(
        "FCurve",
        Value::None,
        vec![
            node("Frame", Value::Numbers(vec![0.0]), Vec::new()),
            node("Value", Value::Numbers(vec![100.0]), Vec::new()),
            node(
                "Interp",
                Value::Tags(vec![Some("Unsupported".to_owned())]),
                Vec::new(),
            ),
        ],
    );
    key.properties.insert("Type", "ImageScale");
    let animation = node("AnimInfo", Value::None, vec![key]);
    assert!(matches!(
        CameraCurve::read(&animation, "ImageScale", None),
        Err(error) if error.to_string().contains("Unsupported CLIP camera interpolation")
    ));
}

#[test]
fn smooth_camera_curves_keep_monotonic_motion() {
    let animation = node(
        "AnimInfo",
        Value::None,
        vec![Node {
            name: "FCurve",
            value: Value::None,
            properties: HashMap::from([("Type", "ImageRotation")]),
            children: vec![
                node("Frame", Value::Numbers(vec![0.0, 2.0, 4.0]), Vec::new()),
                node("Value", Value::Numbers(vec![0.0, 4.0, 6.0]), Vec::new()),
            ],
        }],
    );
    let rotation = CameraCurve::read(&animation, "ImageRotation", None).unwrap();
    assert_eq!(rotation.at(1.0), Some(1.75));
    assert_eq!(rotation.at(3.0), Some(5.25));

    let invalid = node(
        "FCurve",
        Value::None,
        vec![
            node("Frame", Value::Tags(Vec::new()), Vec::new()),
            node("Tag", Value::Numbers(Vec::new()), Vec::new()),
        ],
    );
    assert!(invalid.numbers("Frame").is_none());
    assert!(invalid.strings("Tag").is_none());
}
