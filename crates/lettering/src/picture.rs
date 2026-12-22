//! Знаки-картинки: цветные эмодзи хранятся в шрифте готовыми рисунками, а не контурами.
use crate::typeset::Face;
use skrifa::{
    FontRef, GlyphId, MetadataProvider,
    bitmap::{BitmapData, BitmapGlyph, BitmapStrikes, Origin},
    instance::{LocationRef, Size},
};
use std::io::Cursor;

/// Рисунок знака. Место — в долях кегля от начала знака на опорной линии, ось Y вниз.
#[derive(Clone, Debug, PartialEq)]
pub struct GlyphPicture {
    pub width: u32,
    pub height: u32,
    /// RGBA подряд, цвет умножен на прозрачность.
    pub pixels: Vec<u8>,
    pub left: f32,
    pub top: f32,
    /// Точек рисунка на кегль.
    pub pixels_per_em: f32,
}

impl Face {
    /// Есть ли в шрифте знаки-картинки.
    pub fn has_pictures(&self) -> bool {
        FontRef::from_index(self.font.data.as_ref(), self.font.index)
            .is_ok_and(|font| !BitmapStrikes::new(&font).is_empty())
    }

    /// Самый крупный рисунок знака; `None` — в шрифте его нет или он в незнакомом виде.
    pub fn picture(&self, glyph: u32) -> Option<GlyphPicture> {
        let font = FontRef::from_index(self.font.data.as_ref(), self.font.index).ok()?;
        let strikes = BitmapStrikes::new(&font);
        let found = strikes.glyph_for_size(Size::unscaled(), GlyphId::new(glyph))?;
        let units = font
            .metrics(Size::unscaled(), LocationRef::default())
            .units_per_em;
        place(&found, f32::from(units.max(1)))
    }
}

fn place(found: &BitmapGlyph<'_>, units_per_em: f32) -> Option<GlyphPicture> {
    let (width, height, pixels) = match found.data {
        BitmapData::Png(file) => decode_png(file)?,
        BitmapData::Bgra(bytes) => {
            let pixels = bytes
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|[blue, green, red, alpha]| [*red, *green, *blue, *alpha])
                .collect();
            (found.width, found.height, pixels)
        }
        // Одноцветные рисунки бывают только у старых экранных шрифтов.
        BitmapData::Mask(_) => return None,
    };
    if found.ppem_y <= 0.0 || pixels.len() != width as usize * height as usize * 4 {
        return None;
    }
    let up = found.bearing_y / units_per_em + found.inner_bearing_y / found.ppem_y;
    Some(GlyphPicture {
        width,
        height,
        pixels,
        left: found.bearing_x / units_per_em + found.inner_bearing_x / found.ppem_y,
        top: match found.placement_origin {
            Origin::TopLeft => -up,
            Origin::BottomLeft => -up - height as f32 / found.ppem_y,
        },
        pixels_per_em: found.ppem_y,
    })
}

fn decode_png(file: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let mut decoder = png::Decoder::new(Cursor::new(file));
    decoder.set_transformations(
        png::Transformations::normalize_to_color8() | png::Transformations::ALPHA,
    );
    let mut reader = decoder.read_info().ok()?;
    let mut bytes = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut bytes).ok()?;
    bytes.truncate(info.buffer_size());
    let straight: Vec<[u8; 4]> = match info.color_type {
        png::ColorType::Rgba => bytes.as_chunks::<4>().0.to_vec(),
        png::ColorType::GrayscaleAlpha => bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|[gray, alpha]| [*gray, *gray, *gray, *alpha])
            .collect(),
        _ => return None,
    };
    let pixels = straight
        .iter()
        .flat_map(|[red, green, blue, alpha]| {
            let times = |channel: u8| (u16::from(channel) * u16::from(*alpha) / 255) as u8;
            [times(*red), times(*green), times(*blue), *alpha]
        })
        .collect();
    Some((info.width, info.height, pixels))
}
