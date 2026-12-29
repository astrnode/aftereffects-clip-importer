use crate::container::{be32, field, inflate, le32};
use anyhow::{Context, Result, anyhow, ensure};
use std::io::Write;

const TILE: u32 = 256;
const PLANE: usize = (TILE * TILE) as usize;
const BEGIN: &[u8] = b"\0B\0l\0o\0c\0k\0D\0a\0t\0a\0B\0e\0g\0i\0n\0C\0h\0u\0n\0k";
const END: &[u8] = b"\0B\0l\0o\0c\0k\0D\0a\0t\0a\0E\0n\0d\0C\0h\0u\0n\0k";

#[derive(Debug, Clone, Copy)]
pub(crate) struct Rect(pub [i32; 4]);

impl Rect {
    pub(crate) fn new(bounds: [i32; 4]) -> Self {
        Self(bounds)
    }

    pub(crate) fn size(self) -> [u32; 2] {
        let [x0, y0, x1, y1] = self.0;
        [(x1 - x0) as u32, (y1 - y0) as u32]
    }

    pub(crate) fn relative_to(self, [x, y]: [i64; 2]) -> Result<Self> {
        ensure!(
            x.abs_diff(0) <= 500_000_000 && y.abs_diff(0) <= 500_000_000,
            "Invalid layer origin."
        );
        let [a, b, c, d] = self.0;
        Ok(Self([
            a - x as i32,
            b - y as i32,
            c - x as i32,
            d - y as i32,
        ]))
    }

    pub(crate) fn intersection(self, other: Self) -> Option<Self> {
        let [x0, y0, x1, y1] = self.0;
        let [a, b, c, d] = other.0;
        let joined = [x0.max(a), y0.max(b), x1.min(c), y1.min(d)];
        (joined[0] < joined[2] && joined[1] < joined[3]).then_some(Self(joined))
    }
}

#[derive(Debug)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Image {
    pub(crate) fn blank([width, height]: [u32; 2]) -> Self {
        Self {
            width,
            height,
            rgba: vec![0; width as usize * height as usize * 4],
        }
    }

    pub(crate) fn solid(color: [u8; 4], canvas: [u32; 2], viewport: Rect) -> Self {
        let mut image = Self::blank(viewport.size());
        let Some(Rect([left, top, right, bottom])) =
            viewport.intersection(Rect([0, 0, canvas[0] as i32, canvas[1] as i32]))
        else {
            return image;
        };
        let [x, y, _, _] = viewport.0;
        for row in top..bottom {
            let offset = ((row - y) as usize * image.width as usize + (left - x) as usize) * 4;
            for pixel in image.rgba[offset..offset + (right - left) as usize * 4]
                .as_chunks_mut::<4>()
                .0
            {
                pixel.copy_from_slice(&color);
            }
        }
        image
    }

    pub fn pixels(&self) -> impl Iterator<Item = &[u8; 4]> {
        self.rgba.as_chunks::<4>().0.iter()
    }

    pub(crate) fn pixels_mut(&mut self) -> impl Iterator<Item = &mut [u8; 4]> {
        self.rgba.as_chunks_mut::<4>().0.iter_mut()
    }

    pub fn is_empty(&self) -> bool {
        self.pixels().all(|pixel| pixel[3] == 0)
    }

    pub(crate) fn fit([width, height]: [u32; 2], edge: u32) -> [u32; 2] {
        let long = width.max(height);
        if edge == 0 || long <= edge {
            return [width, height];
        }
        [width, height].map(|dimension| {
            (u64::from(dimension) * u64::from(edge) / u64::from(long)).max(1) as u32
        })
    }

    /// Sample in pixel-center coordinates, interpolating in premultiplied alpha.
    pub(crate) fn sample(&self, [x, y]: [f64; 2]) -> [u8; 4] {
        if !(-1.0..f64::from(self.width)).contains(&x)
            || !(-1.0..f64::from(self.height)).contains(&y)
        {
            return [0; 4];
        }
        let left = x.floor() as i32;
        let top = y.floor() as i32;
        let dx = x - f64::from(left);
        let dy = y - f64::from(top);
        let pixels = self.rgba.as_chunks::<4>().0;
        let at = |x: i32, y: i32| {
            if (0..self.width as i32).contains(&x) && (0..self.height as i32).contains(&y) {
                pixels[y as usize * self.width as usize + x as usize]
            } else {
                [0; 4]
            }
        };
        if dx == 0.0 && dy == 0.0 {
            return at(left, top);
        }
        let mut channels = [0.0; 4];
        for (pixel, weight) in [
            (at(left, top), (1.0 - dx) * (1.0 - dy)),
            (at(left + 1, top), dx * (1.0 - dy)),
            (at(left, top + 1), (1.0 - dx) * dy),
            (at(left + 1, top + 1), dx * dy),
        ] {
            let alpha = f64::from(pixel[3]) * weight;
            for i in 0..3 {
                channels[i] += f64::from(pixel[i]) * alpha;
            }
            channels[3] += alpha;
        }
        let alpha = channels[3];
        if alpha < 0.5 {
            return [0; 4];
        }
        [
            (channels[0] / alpha).round() as u8,
            (channels[1] / alpha).round() as u8,
            (channels[2] / alpha).round() as u8,
            alpha.round() as u8,
        ]
    }

    pub fn preview(&self, edge: u32) -> Option<Self> {
        let [out_width, out_height] = Self::fit([self.width, self.height], edge);
        if [out_width, out_height] == [self.width, self.height] {
            return None;
        }
        let mut output = Self::blank([out_width, out_height]);
        let scale = |position: u32, from: u32, to: u32| {
            (u64::from(position) * u64::from(to) / u64::from(from)) as u32
        };
        for y in 0..out_height {
            let top = scale(y, out_height, self.height);
            let bottom = scale(y + 1, out_height, self.height).max(top + 1);
            for x in 0..out_width {
                let left = scale(x, out_width, self.width);
                let right = scale(x + 1, out_width, self.width).max(left + 1);
                let mut color = [0_u64; 3];
                let mut alpha = 0_u64;
                for yy in top..bottom {
                    for xx in left..right {
                        let index = ((yy * self.width + xx) * 4) as usize;
                        let a = u64::from(self.rgba[index + 3]);
                        alpha += a;
                        for (c, sum) in color.iter_mut().enumerate() {
                            *sum += u64::from(self.rgba[index + c]) * a;
                        }
                    }
                }
                let dest = ((y * out_width + x) * 4) as usize;
                for (c, sum) in color.into_iter().enumerate() {
                    output.rgba[dest + c] = (sum + alpha / 2).checked_div(alpha).unwrap_or(0) as u8;
                }
                let area = u64::from(right - left) * u64::from(bottom - top);
                output.rgba[dest + 3] = ((alpha + area / 2) / area) as u8;
            }
        }
        Some(output)
    }

    pub(crate) fn apply_mask(&mut self, mask: &Self) {
        for (pixel, mask) in self.pixels_mut().zip(mask.pixels()) {
            pixel[3] = (u16::from(pixel[3]) * u16::from(mask[3]) / 255) as u8;
        }
    }

    pub(crate) fn opacity(&mut self, opacity: f64) {
        if opacity < 1.0 {
            for p in self.pixels_mut() {
                p[3] = (p[3] as f64 * opacity) as u8;
            }
        }
    }
}

struct TileFormat {
    size: [u32; 2],
    columns: u32,
    rows: u32,
    mode: u32,
    channels: u32,
    depth: u32,
    default: Option<[u8; 4]>,
}

impl TileFormat {
    fn read(attribute: &[u8]) -> Result<Self> {
        let initial = be32(attribute, 0)? as usize;
        let parameter = be32(attribute, 4)? as usize;
        let init_color_size = be32(attribute, 8)? as usize;
        let blocks = be32(attribute, 12)? as usize;
        let color = initial
            .checked_add(parameter)
            .context("Invalid offscreen parameter length.")?;
        ensure!(
            initial == 16
                && parameter >= 54
                && init_color_size >= 42
                && color
                    .checked_add(init_color_size)
                    .and_then(|n| n.checked_add(blocks))
                    == Some(attribute.len())
                && attribute.get(20..38) == Some(b"\0P\0a\0r\0a\0m\0e\0t\0e\0r")
                && attribute.get(color + 4..color + 22) == Some(b"\0I\0n\0i\0t\0C\0o\0l\0o\0r"),
            "Unsupported CLIP offscreen attributes."
        );
        let size = [be32(attribute, 38)?, be32(attribute, 42)?];
        let columns = be32(attribute, 46)?;
        let rows = be32(attribute, 50)?;
        ensure!(
            size[0] > 0
                && size[1] > 0
                && columns == size[0].div_ceil(TILE)
                && rows == size[1].div_ceil(TILE)
                && u64::from(columns) * u64::from(rows) <= 262_144,
            "Invalid CLIP raster dimensions."
        );
        let default = if be32(attribute, color + 26)? == 0 {
            None
        } else {
            Some(field(attribute, color + 30)?)
        };
        Ok(Self {
            size,
            columns,
            rows,
            mode: be32(attribute, 54)?,
            channels: be32(attribute, 62)?,
            depth: be32(attribute, 66)?,
            default,
        })
    }

    fn decoded_size(&self) -> Result<usize> {
        Ok(match (self.mode, self.channels, self.depth) {
            (33, 4, 5) => PLANE * 5,
            (17, 1, 2) => PLANE * 2,
            (17, 1, 1) => PLANE / 4,
            (1, 0, 1) => PLANE,
            (mode, channels, depth) => {
                return Err(anyhow!(
                    "Unsupported CLIP tile encoding ({mode}, {channels}, {depth})."
                ));
            }
        })
    }

    fn rgba(&self, tile: &[u8], index: usize) -> [u8; 4] {
        match self.mode {
            33 => {
                let p = PLANE + 4 * index;
                [tile[p + 2], tile[p + 1], tile[p], tile[index]]
            }
            17 if self.depth == 2 => [
                tile[PLANE + index],
                tile[PLANE + index],
                tile[PLANE + index],
                tile[index],
            ],
            17 => {
                let bit = 0x80 >> (index % 8);
                let alpha = if tile[index / 8] & bit != 0 { 255 } else { 0 };
                let grey = if tile[PLANE / 8 + index / 8] & bit != 0 {
                    255
                } else {
                    0
                };
                [grey, grey, grey, alpha]
            }
            _ => [0, 0, 0, tile[index]],
        }
    }
}

pub(crate) fn decode(attribute: &[u8], data: Option<&[u8]>, viewport: Rect) -> Result<Image> {
    let format = TileFormat::read(attribute)?;
    let mut img = Image::blank(viewport.size());
    let [origin_x, origin_y, _, _] = viewport.0;
    let Some(bounds) =
        viewport.intersection(Rect([0, 0, format.size[0] as i32, format.size[1] as i32]))
    else {
        return Ok(img);
    };
    if let Some(mut color) = format.default {
        if format.channels == 0 {
            color = [0, 0, 0, color[0]];
        }
        let [x0, y0, x1, y1] = bounds.0;
        for y in y0..y1 {
            let row = ((y - origin_y) as usize * img.width as usize + (x0 - origin_x) as usize) * 4;
            for px in img.rgba[row..row + 4 * (x1 - x0) as usize]
                .as_chunks_mut::<4>()
                .0
            {
                px.copy_from_slice(&color);
            }
        }
    }
    let Some(data) = data else { return Ok(img) };
    let mut position = 0;
    let total = format.columns * format.rows;
    let mut seen = vec![false; total as usize];
    while data.get(position + 8..position + 46) == Some(BEGIN) {
        let length = be32(data, position)? as usize;
        let end = position
            .checked_add(length)
            .filter(|end| *end <= data.len())
            .context("Invalid CLIP tile length.")?;
        ensure!(
            length >= 104
                && be32(data, position + 4)? == 19
                && data.get(end - END.len()..end) == Some(END),
            "Invalid CLIP tile record."
        );
        let index = be32(data, position + 46)?;
        ensure!(
            index < total && !seen[index as usize],
            "Invalid or duplicate CLIP tile index."
        );
        seen[index as usize] = true;
        let x = ((index % format.columns) * TILE) as i32;
        let y = ((index / format.columns) * TILE) as i32;
        let present = be32(data, position + 62)? != 0;
        if present
            && let Some(Rect([x0, y0, x1, y1])) =
                bounds.intersection(Rect([x, y, x + TILE as i32, y + TILE as i32]))
        {
            let decoded = format.decoded_size()?;
            let clen = le32(data, position + 70)? as usize;
            ensure!(
                be32(data, position + 50)? as usize == decoded
                    && be32(data, position + 54)? == TILE
                    && be32(data, position + 58)? == TILE
                    && be32(data, position + 66)? as usize == clen + 4
                    && length == clen + 112,
                "Invalid CLIP tile geometry or encoded length."
            );
            let bytes = inflate(&data[position + 74..position + 74 + clen], decoded)?;
            for yy in y0..y1 {
                let src = (yy - y) as usize * TILE as usize + (x0 - x) as usize;
                let dst =
                    ((yy - origin_y) as usize * img.width as usize + (x0 - origin_x) as usize) * 4;
                let row = &mut img.rgba[dst..dst + 4 * (x1 - x0) as usize];
                for (index, pixel) in (src..).zip(row.as_chunks_mut::<4>().0) {
                    *pixel = format.rgba(&bytes, index);
                }
            }
        }
        position = end;
    }
    ensure!(
        position != 0 || data.is_empty(),
        "Expected CLIP raster tile data."
    );
    Ok(img)
}

pub fn write_png(image: &Image, output: impl Write) -> Result<()> {
    let mut encoder = png::Encoder::new(output, image.width, image.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    // Clip Studio PNG exports use white RGB for fully transparent pixels.
    // Preserve straight color wherever any alpha is present.
    let mut rgba = image.rgba.clone();
    for pixel in rgba.as_chunks_mut::<4>().0 {
        if pixel[3] == 0 {
            pixel[..3].fill(255);
        }
    }
    encoder.write_header()?.write_image_data(&rgba)?;
    Ok(())
}

#[cfg(test)]
#[path = "tests/pixels.rs"]
mod tests;
