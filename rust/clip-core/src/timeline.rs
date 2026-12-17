use crate::container::{Container, field, inflate, le32};
use anyhow::{Context, Result, anyhow, ensure};
use std::collections::HashMap;

const MAX_MIXER: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone)]
pub(crate) struct Action {
    pub start: f64,
    pub end: f64,
    source_start: f64,
    source_end: f64,
    times: Vec<f64>,
    tags: Vec<Option<String>>,
}

impl Action {
    pub fn boundaries(&self) -> impl Iterator<Item = f64> + '_ {
        let source_length = self.source_end - self.source_start;
        self.times
            .iter()
            .filter(move |_| source_length > 0.0)
            .map(move |time| {
                self.start + (time - self.source_start) * (self.end - self.start) / source_length
            })
            .filter(move |time| self.start < *time && *time < self.end)
            .chain([self.start, self.end])
    }

    pub fn tag_at(&self, tick: f64) -> Option<&str> {
        let source = source_time(
            [self.start, self.end, self.source_start, self.source_end],
            tick,
        );
        let position = self.times.partition_point(|time| *time <= source + 1e-5);
        self.tags.get(position.checked_sub(1)?)?.as_deref()
    }
}

enum Value {
    None,
    Number(f64),
    Pair([f64; 2]),
    Numbers(Vec<f64>),
    Tags(Vec<Option<String>>),
}

struct Node<'a> {
    name: &'a str,
    value: Value,
    properties: HashMap<&'a str, &'a str>,
    children: Vec<Node<'a>>,
}

impl<'a> Node<'a> {
    fn child(&self, name: &str) -> Option<&Self> {
        self.children.iter().find(|node| node.name == name)
    }

    fn number(&self, name: &str) -> Option<f64> {
        match self.child(name)?.value {
            Value::Number(number) => Some(number),
            _ => None,
        }
    }

    fn numbers(&self, name: &str) -> Option<&[f64]> {
        match &self.child(name)?.value {
            Value::Numbers(numbers) => Some(numbers),
            _ => None,
        }
    }

    fn strings(&self, name: &str) -> Option<&[Option<String>]> {
        match &self.child(name)?.value {
            Value::Tags(strings) => Some(strings),
            _ => None,
        }
    }

    fn find<'b>(&'b self, name: &str, result: &mut Vec<&'b Self>) {
        if self.name == name {
            result.push(self);
        }
        for child in &self.children {
            child.find(name, result);
        }
    }
}

struct Mixer<'a> {
    data: &'a [u8],
    position: usize,
    strings: Vec<&'a str>,
    revision_has_offsets: bool,
}

impl<'a> Mixer<'a> {
    fn new(data: &'a [u8]) -> Result<Self> {
        ensure!(
            matches!(data.get(..12), Some(b"cmt 0100binc" | b"cmt 0110binc")) && data.len() >= 20,
            "Unsupported CLIP action mixer format."
        );
        ensure!(
            le32(data, 12)? == crc32fast::hash(&data[16..]),
            "Invalid CLIP action mixer checksum."
        );
        let mut reader = Self {
            data,
            position: 16,
            strings: Vec::new(),
            revision_has_offsets: &data[4..8] == b"0110",
        };
        for _ in 0..reader.count()? {
            let size = reader.take(1)?[0] as usize;
            let string = std::str::from_utf8(reader.take(size)?)?;
            reader.strings.push(string);
        }
        Ok(reader)
    }

    fn take(&mut self, length: usize) -> Result<&'a [u8]> {
        let end = self
            .position
            .checked_add(length)
            .context("CLIP action mixer data overflow.")?;
        let data = self
            .data
            .get(self.position..end)
            .context("Truncated CLIP action mixer.")?;
        self.position = end;
        Ok(data)
    }

    fn word(&mut self) -> Result<u32> {
        le32(self.take(4)?, 0)
    }

    fn count(&mut self) -> Result<usize> {
        let n = self.word()? as usize;
        ensure!(
            n <= 250_000 && n <= self.data.len() - self.position,
            "Invalid CLIP mixer record count."
        );
        Ok(n)
    }

    fn string(&mut self) -> Result<Option<&'a str>> {
        let id = self.word()?;
        if id == u32::MAX {
            return Ok(None);
        }
        Ok(Some(
            *self
                .strings
                .get(id as usize)
                .context("Invalid CLIP action mixer string index.")?,
        ))
    }

    fn node(&mut self, depth: usize) -> Result<Node<'a>> {
        ensure!(depth <= 64, "CLIP action mixer nesting is too deep.");
        if self.revision_has_offsets {
            self.take(12)?;
        }
        let name = self.string()?.unwrap_or("");
        let kind = self.string()?.unwrap_or("null");
        let value = if kind == "null" {
            Value::None
        } else if let Some(base) = kind.strip_suffix("[]") {
            let count = self.count()?;
            match (name, base) {
                ("Frame" | "Value" | "LeftSlope" | "RightSlope", "Single" | "Double") => {
                    Value::Numbers(
                        (0..count)
                            .map(|_| self.number(base))
                            .collect::<Result<_>>()?,
                    )
                }
                ("Tag" | "Interp", "String") => Value::Tags(
                    (0..count)
                        .map(|_| self.string().map(|tag| tag.map(str::to_owned)))
                        .collect::<Result<_>>()?,
                ),
                _ => {
                    self.take(count * value_size(base)?)?;
                    Value::None
                }
            }
        } else if name == "Param" && matches!(kind, "Float2" | "Double2") {
            let scalar = if kind == "Float2" { "Single" } else { "Double" };
            Value::Pair([self.number(scalar)?, self.number(scalar)?])
        } else if matches!(name, "Start" | "End" | "BlendEnable")
            || name == "Param" && matches!(kind, "Single" | "Double")
        {
            Value::Number(self.number(kind)?)
        } else {
            self.take(value_size(kind)?)?;
            Value::None
        };
        let mut properties = HashMap::new();
        for _ in 0..self.count()? {
            if let (Some(key), Some(value)) = (self.string()?, self.string()?) {
                properties.insert(key, value);
            }
        }
        let children = (0..self.count()?)
            .map(|_| self.node(depth + 1))
            .collect::<Result<_>>()?;
        Ok(Node {
            name,
            value,
            properties,
            children,
        })
    }

    fn number(&mut self, kind: &str) -> Result<f64> {
        Ok(match kind {
            "Byte" => self.take(1)?[0] as f64,
            "SByte" => self.take(1)?[0] as i8 as f64,
            "UInt16" => u16::from_le_bytes(field(self.take(2)?, 0)?) as f64,
            "Int16" => i16::from_le_bytes(field(self.take(2)?, 0)?) as f64,
            "Int32" => self.word()? as i32 as f64,
            "UInt32" => self.word()? as f64,
            "Single" => f32::from_bits(self.word()?) as f64,
            "Double" => f64::from_le_bytes(field(self.take(8)?, 0)?),
            _ => return Err(anyhow!("Unexpected CLIP numeric type {kind}.")),
        })
    }
}

fn value_size(kind: &str) -> Result<usize> {
    Ok(match kind {
        "Byte" | "SByte" => 1,
        "UInt16" | "Int16" => 2,
        "UInt32" | "Int32" | "Single" | "String" => 4,
        "Double" | "Float2" => 8,
        "Float3" => 12,
        "Double2" | "Quat" => 16,
        "Double3" => 24,
        "Matrix44" => 64,
        _ => return Err(anyhow!("Unsupported CLIP action mixer type {kind}.")),
    })
}

fn mixer_bytes(container: &Container, reference: &[u8], size: usize) -> Result<Option<Vec<u8>>> {
    if size == 0 {
        return Ok(None);
    }
    ensure!(
        size <= MAX_MIXER,
        "CLIP action mixer exceeds its size limit."
    );
    let external = container.external(reference, MAX_MIXER)?;
    let body = external.as_deref().unwrap_or(reference);
    let flat = if body.starts_with(b"cmt ") {
        external.unwrap_or_else(|| reference.to_vec())
    } else {
        ensure!(
            body.len() > 4 && le32(body, 0)? as usize == body.len() - 4,
            "Missing CLIP action mixer data."
        );
        inflate(&body[4..], size)?
    };
    ensure!(flat.len() == size, "Unexpected CLIP action mixer size.");
    Ok(Some(flat))
}

fn mixer_tree(flat: &[u8]) -> Result<Node<'_>> {
    let mut reader = Mixer::new(flat)?;
    let root = reader.node(0)?;
    ensure!(
        reader.position == flat.len(),
        "Unexpected bytes after the CLIP action mixer."
    );
    Ok(root)
}

fn clip_bounds(clip: &Node<'_>) -> Result<[f64; 4]> {
    let time = clip
        .child("TimeClip")
        .context("CLIP TimeClip is missing.")?;
    let motion = clip
        .child("MotionClip")
        .context("CLIP MotionClip is missing.")?;
    let [Some(start), Some(end), Some(source_start), Some(source_end)] = [
        time.number("Start"),
        time.number("End"),
        motion.number("Start"),
        motion.number("End"),
    ] else {
        return Err(anyhow!("Missing CLIP clip placement bounds."));
    };
    let bounds = [start, end, source_start, source_end];
    ensure!(
        bounds.into_iter().all(f64::is_finite) && end > start && source_end >= source_start,
        "Invalid CLIP clip placement bounds."
    );
    ensure!(
        clip.child("MotionBlend")
            .and_then(|node| node.number("BlendEnable"))
            .unwrap_or(0.0)
            == 0.0,
        "Blended CLIP action placements are unsupported."
    );
    Ok(bounds)
}

fn source_time([start, end, source_start, source_end]: [f64; 4], tick: f64) -> f64 {
    source_start + (tick - start) * (source_end - source_start) / (end - start)
}

pub(crate) fn read_actions(
    container: &Container,
    reference: &[u8],
    size: usize,
) -> Result<(Vec<Action>, bool)> {
    let Some(flat) = mixer_bytes(container, reference, size)? else {
        return Ok((Vec::new(), false));
    };
    let root = mixer_tree(&flat)?;
    let mut all_curves = Vec::new();
    root.find("FCurve", &mut all_curves);
    let has_transforms = all_curves
        .iter()
        .any(|node| node.properties.get("Type") != Some(&"ImageCelName"));
    let mut clips = Vec::new();
    root.find("ActionNodeClip", &mut clips);
    let mut actions = Vec::new();
    for clip in clips {
        let [start, end, source_start, source_end] = clip_bounds(clip)?;
        let mut curves = Vec::new();
        clip.find("FCurve", &mut curves);
        let mut selection = curves
            .into_iter()
            .filter(|node| node.properties.get("Type") == Some(&"ImageCelName"));
        let (times, tags) = match selection.next() {
            None => (Vec::new(), Vec::new()),
            Some(curve) => {
                ensure!(
                    selection.next().is_none(),
                    "Multiple cel selection curves in one CLIP placement."
                );
                let times = match curve.child("Frame").map(|node| &node.value) {
                    Some(Value::Numbers(times)) => times.clone(),
                    _ => Vec::new(),
                };
                let tags = match curve.child("Tag").map(|node| &node.value) {
                    Some(Value::Tags(tags)) => tags.clone(),
                    _ => Vec::new(),
                };
                ensure!(
                    times.len() == tags.len()
                        && times.iter().all(|n| n.is_finite())
                        && times.windows(2).all(|pair| pair[0] <= pair[1]),
                    "Invalid CLIP cel assignments."
                );
                (times, tags)
            }
        };
        actions.push(Action {
            start,
            end,
            source_start,
            source_end,
            times,
            tags,
        });
    }
    actions.sort_by(|a, b| a.start.total_cmp(&b.start));
    Ok((actions, has_transforms))
}

#[derive(Clone, Copy)]
pub(crate) struct CameraPose {
    pub center: [f64; 2],
    pub position: [f64; 2],
    pub scale: [f64; 2],
    pub rotation: f64,
}

pub(crate) struct CameraAction {
    bounds: [f64; 4],
    center: [CameraCurve; 2],
    position: [CameraCurve; 2],
    rotation: CameraCurve,
    scale: CameraCurve,
    pub has_opacity_keys: bool,
}

impl CameraAction {
    pub fn placement(&self) -> Action {
        let [start, end, source_start, source_end] = self.bounds;
        Action {
            start,
            end,
            source_start,
            source_end,
            times: Vec::new(),
            tags: Vec::new(),
        }
    }

    pub fn contains(&self, tick: f64) -> bool {
        self.bounds[0] <= tick + 1e-7 && tick + 1e-7 < self.bounds[1]
    }

    pub fn pose(&self, tick: f64, default: CameraPose) -> CameraPose {
        let time = source_time(self.bounds, tick);
        CameraPose {
            center: std::array::from_fn(|axis| {
                self.center[axis].at(time).unwrap_or(default.center[axis])
            }),
            position: std::array::from_fn(|axis| {
                self.position[axis]
                    .at(time)
                    .unwrap_or(default.position[axis])
            }),
            rotation: self.rotation.at(time).unwrap_or(default.rotation),
            scale: self
                .scale
                .at(time)
                .map_or(default.scale, |scale| [scale / 100.0; 2]),
        }
    }
}

#[derive(Clone, Copy)]
enum Interpolation {
    Hold,
    Linear,
    Smooth,
}

struct CameraKey {
    time: f64,
    value: f64,
    interpolation: Interpolation,
    left_slope: Option<f64>,
    right_slope: Option<f64>,
}

struct CameraCurve {
    default: Option<f64>,
    keys: Vec<CameraKey>,
}

impl CameraCurve {
    fn read(anim: &Node<'_>, name: &str, axis: Option<usize>) -> Result<Self> {
        let param = anim.children.iter().find(|node| {
            node.name == "Param" && node.properties.get("Name").copied() == Some(name)
        });
        let default = match (param.map(|node| &node.value), axis) {
            (Some(Value::Number(value)), None) => Some(*value),
            (Some(Value::Pair(pair)), Some(index)) => Some(pair[index]),
            _ => None,
        };
        ensure!(
            default.is_none_or(f64::is_finite),
            "Invalid CLIP camera {name} parameter."
        );
        let axis_name = axis.map(|index| ["X", "Y"][index]);
        let Some(curve) = anim.children.iter().find(|node| {
            node.name == "FCurve"
                && node.properties.get("Type").copied() == Some(name)
                && node.properties.get("Axis").copied() == axis_name
        }) else {
            return Ok(Self {
                default,
                keys: Vec::new(),
            });
        };
        let times = curve
            .numbers("Frame")
            .context("CLIP camera key times are missing.")?;
        let values = curve
            .numbers("Value")
            .context("CLIP camera key values are missing.")?;
        let modes = curve.strings("Interp");
        let left = curve.numbers("LeftSlope");
        let right = curve.numbers("RightSlope");
        ensure!(
            times.windows(2).all(|pair| pair[0] < pair[1])
                && [Some(times), Some(values), left, right]
                    .into_iter()
                    .flatten()
                    .all(|data| {
                        data.len() == times.len() && data.iter().copied().all(f64::is_finite)
                    })
                && modes.is_none_or(|data| data.len() == times.len()),
            "Invalid CLIP camera {name} curve."
        );
        let mut keys = Vec::with_capacity(times.len());
        for (index, (&time, &value)) in times.iter().zip(values).enumerate() {
            let interpolation = match modes.and_then(|data| data[index].as_deref()) {
                Some("Constant") => Interpolation::Hold,
                Some("Linear") => Interpolation::Linear,
                None | Some("Smooth" | "Cubic" | "Hermite" | "Auto") => Interpolation::Smooth,
                Some(mode) => {
                    return Err(anyhow!("Unsupported CLIP camera interpolation {mode:?}."));
                }
            };
            keys.push(CameraKey {
                time,
                value,
                interpolation,
                left_slope: left.map(|data| data[index]),
                right_slope: right.map(|data| data[index]),
            });
        }
        Ok(Self { default, keys })
    }

    fn auto_slope(&self, index: usize) -> f64 {
        if index == 0 || index + 1 == self.keys.len() {
            return 0.0;
        }
        let [a, b, c] = [
            &self.keys[index - 1],
            &self.keys[index],
            &self.keys[index + 1],
        ];
        let left = (b.value - a.value) / (b.time - a.time);
        let right = (c.value - b.value) / (c.time - b.time);
        if left.is_sign_positive() == right.is_sign_positive() {
            left.signum() * left.abs().min(right.abs())
        } else {
            0.0
        }
    }

    fn at(&self, time: f64) -> Option<f64> {
        let Some(first) = self.keys.first() else {
            return self.default;
        };
        let next = self.keys.partition_point(|key| key.time <= time + 1e-7);
        if next == 0 {
            return Some(first.value);
        }
        let a = &self.keys[next - 1];
        let Some(b) = self.keys.get(next) else {
            return Some(a.value);
        };
        let span = b.time - a.time;
        let t = ((time - a.time) / span).clamp(0.0, 1.0);
        Some(match a.interpolation {
            Interpolation::Hold => a.value,
            Interpolation::Linear => a.value + (b.value - a.value) * t,
            Interpolation::Smooth => {
                let outgoing = a.right_slope.unwrap_or_else(|| self.auto_slope(next - 1));
                let incoming = b.left_slope.unwrap_or_else(|| self.auto_slope(next));
                a.value
                    + (b.value - a.value) * t * t * (3.0 - 2.0 * t)
                    + span * t * (1.0 - t) * ((1.0 - t) * outgoing - t * incoming)
            }
        })
    }
}

pub(crate) fn read_camera_actions(
    container: &Container,
    reference: &[u8],
    size: usize,
) -> Result<Vec<CameraAction>> {
    let Some(flat) = mixer_bytes(container, reference, size)? else {
        return Ok(Vec::new());
    };
    let root = mixer_tree(&flat)?;
    let mut clips = Vec::new();
    root.find("ActionNodeClip", &mut clips);
    let mut actions = Vec::with_capacity(clips.len());
    for clip in clips {
        let anim = clip
            .child("AnimInfo")
            .context("CLIP camera animation is missing.")?;
        actions.push(CameraAction {
            bounds: clip_bounds(clip)?,
            center: [
                CameraCurve::read(anim, "ImageCenter", Some(0))?,
                CameraCurve::read(anim, "ImageCenter", Some(1))?,
            ],
            position: [
                CameraCurve::read(anim, "ImagePosition", Some(0))?,
                CameraCurve::read(anim, "ImagePosition", Some(1))?,
            ],
            rotation: CameraCurve::read(anim, "ImageRotation", None)?,
            scale: CameraCurve::read(anim, "ImageScale", None)?,
            has_opacity_keys: !CameraCurve::read(anim, "Opacity", None)?.keys.is_empty(),
        });
    }
    actions.sort_by(|a, b| a.bounds[0].total_cmp(&b.bounds[0]));
    Ok(actions)
}

#[cfg(test)]
#[path = "tests/timeline.rs"]
mod tests;
