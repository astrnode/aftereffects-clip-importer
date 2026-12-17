use crate::{
    container::{be32, field},
    pixels::Rect,
    timeline::{CameraAction, CameraPose},
};
use anyhow::{Result, ensure};
use serde::Serialize;
use std::ops::Range;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Camera {
    #[serde(skip)]
    pub layer_id: i64,
    pub size: [u32; 2],
    fixed_offset: [f64; 2],
    pub frames: Vec<CameraFrame>,
    #[serde(skip)]
    artwork_bounds: [f64; 4],
}

#[derive(Serialize)]
pub(crate) struct CameraFrame {
    pub frame: i32,
    pub position: [f64; 2],
    pub scale: [f64; 2],
    pub rotation: f64,
}

impl Camera {
    pub fn read(
        layer_id: i64,
        snapshot: &[u8],
        crop: Option<[i32; 4]>,
        canvas: [u32; 2],
        frames: Range<i32>,
        fps: f64,
        actions: &[CameraAction],
    ) -> Result<Self> {
        ensure!(
            snapshot.len() == 184
                && be32(snapshot, 0)? == 120
                && be32(snapshot, 4)? == 16
                && be32(snapshot, 8)? == 4,
            "Unsupported CLIP 2D camera geometry."
        );
        let size = [be32(snapshot, 32)?, be32(snapshot, 36)?];
        ensure!(
            size.into_iter().all(|n| (1..=30_000).contains(&n))
                && u64::from(size[0]) * u64::from(size[1]) <= 64_000_000,
            "CLIP 2D camera output dimensions exceed the supported range."
        );
        let read = |offset| -> Result<f64> { Ok(f64::from_be_bytes(field(snapshot, offset)?)) };
        let default = CameraPose {
            scale: [read(40)?, read(48)?],
            rotation: read(56)?,
            position: [read(64)?, read(72)?],
            center: [read(80)?, read(88)?],
        };
        let fixed_offset = match crop {
            Some([x, y, _, _]) => [-f64::from(x), -f64::from(y)],
            None => {
                std::array::from_fn(|axis| (f64::from(size[axis]) - f64::from(canvas[axis])) / 2.0)
            }
        };
        let mut artwork_bounds = [0.0, 0.0, f64::from(canvas[0]), f64::from(canvas[1])];
        let frames = frames
            .map(|frame| {
                let tick = f64::from(frame) * 60.0 / fps;
                let pose = actions
                    .iter()
                    .rev()
                    .find(|action| action.contains(tick))
                    .map_or(default, |action| action.pose(tick, default));
                let key = CameraFrame::from_pose(frame, pose)?;
                let (sin, cos) = pose.rotation.to_radians().sin_cos();
                for x in [0.0, f64::from(size[0])] {
                    for y in [0.0, f64::from(size[1])] {
                        let dx = (x - pose.center[0]) * pose.scale[0];
                        let dy = (y - pose.center[1]) * pose.scale[1];
                        let x = pose.position[0] + cos * dx - sin * dy;
                        let y = pose.position[1] + sin * dx + cos * dy;
                        ensure!(
                            x.is_finite() && y.is_finite(),
                            "Invalid CLIP 2D camera view bounds."
                        );
                        artwork_bounds[0] = artwork_bounds[0].min(x);
                        artwork_bounds[1] = artwork_bounds[1].min(y);
                        artwork_bounds[2] = artwork_bounds[2].max(x);
                        artwork_bounds[3] = artwork_bounds[3].max(y);
                    }
                }
                Ok(key)
            })
            .collect::<Result<_>>()?;
        Ok(Self {
            layer_id,
            size,
            fixed_offset,
            frames,
            artwork_bounds,
        })
    }

    pub fn artwork_viewport(&self, canvas: [u32; 2]) -> Result<Rect> {
        let [left, top, right, bottom] = self.artwork_bounds;
        let bounds = [left.floor(), top.floor(), right.ceil(), bottom.ceil()];
        let [width, height] = [bounds[2] - bounds[0], bounds[3] - bounds[1]];
        ensure!(
            width <= 30_000.0 && height <= 30_000.0 && width * height <= 64_000_000.0,
            "The 2D camera sweep and source canvas exceed the supported After Effects artwork size."
        );
        let [x0, y0, x1, y1] = bounds.map(|value| value as i32);
        let nominal = [0, 0, canvas[0] as i32, canvas[1] as i32];
        // A sampling border preserves edge pixels where the camera reveals off-canvas artwork.
        let padded = [
            x0 - i32::from(x0 < nominal[0]),
            y0 - i32::from(y0 < nominal[1]),
            x1 + i32::from(x1 > nominal[2]),
            y1 + i32::from(y1 > nominal[3]),
        ];
        let [w, h] = Rect(padded).size();
        if w <= 30_000 && h <= 30_000 && u64::from(w) * u64::from(h) <= 64_000_000 {
            Ok(Rect(padded))
        } else {
            Ok(Rect([x0, y0, x1, y1]))
        }
    }
}

impl CameraFrame {
    pub fn outline(&self, [width, height]: [u32; 2]) -> [[f64; 2]; 4] {
        let [w, h] = [f64::from(width), f64::from(height)];
        let (sin, cos) = (-self.rotation).to_radians().sin_cos();
        let [sx, sy] = self.scale.map(|scale| 100.0 / scale);
        // The null maps canvas coordinates into the cut. Invert it for the viewfinder corners.
        [[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]].map(|[x, y]| {
            let [dx, dy] = [x - self.position[0], y - self.position[1]];
            [(cos * dx - sin * dy) * sx, (sin * dx + cos * dy) * sy]
        })
    }

    fn from_pose(frame: i32, pose: CameraPose) -> Result<Self> {
        ensure!(
            pose.position
                .into_iter()
                .chain(pose.center)
                .chain([pose.rotation])
                .all(f64::is_finite)
                && pose
                    .scale
                    .into_iter()
                    .all(|scale| scale.is_finite() && scale > 0.0),
            "Invalid CLIP 2D camera placement."
        );
        let rotation = -pose.rotation;
        let (sin, cos) = rotation.to_radians().sin_cos();
        ensure!(
            (pose.scale[0] - pose.scale[1]).abs() < 1e-9 || sin.abs() < 1e-9,
            "A rotated CLIP camera with unequal axis scales needs a skew transform."
        );
        let [x, y] = pose.position;
        // The saved camera maps its local pivot to position on the canvas.
        // The parent null applies the inverse, mapping artwork into the output frame.
        let position = [
            pose.center[0] - (cos * x - sin * y) / pose.scale[0],
            pose.center[1] - (sin * x + cos * y) / pose.scale[1],
        ];
        let scale = pose.scale.map(|value| 100.0 / value);
        ensure!(
            position.into_iter().chain(scale).all(f64::is_finite),
            "CLIP 2D camera transform exceeds the supported range."
        );
        Ok(Self {
            frame,
            position,
            scale,
            rotation,
        })
    }
}

#[cfg(test)]
mod tests {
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
}
