//! Цветные знаки: рисунок из шрифта один раз загружается в видеопамять.
use super::shapes::EmojiPlace;
use crate::error::Result;
use gpu::{Format, Gpu, Purpose, Size, Texture};
use lettering::{Face, Typeset};

/// Сколько рисунков помнить: в титре их единицы. При превышении запас начинается заново.
const CACHE_LIMIT: usize = 128;

struct Emoji {
    face: Face,
    glyph: u32,
    /// `None` — рисунка у знака нет: это обычная буква или пробел.
    picture: Option<(Texture, EmojiPlace)>,
}

#[derive(Default)]
pub(super) struct Emojis(Vec<Emoji>);

impl Emojis {
    /// Рисунок каждого знака набора: номер для [`Self::texture`] и место.
    pub(super) fn of(
        &mut self,
        gpu: &Gpu,
        set: &Typeset,
    ) -> Result<Vec<Option<(usize, EmojiPlace)>>> {
        if self.0.len() >= CACHE_LIMIT {
            self.0.clear();
        }
        let mut found = Vec::with_capacity(set.glyphs.len());
        for glyph in &set.glyphs {
            let face = &set.faces[glyph.face];
            // Шрифт с одними контурами не проверяем по каждой букве.
            if !face.has_pictures() {
                found.push(None);
                continue;
            }
            let index = self.index(gpu, face, glyph.glyph)?;
            let place = self.0[index].picture.as_ref().map(|(_, place)| *place);
            found.push(place.map(|place| (index, place)));
        }
        Ok(found)
    }

    pub(super) fn texture(&self, index: usize) -> Option<&Texture> {
        let emoji = self.0.get(index)?;
        emoji.picture.as_ref().map(|(texture, _)| texture)
    }

    fn index(&mut self, gpu: &Gpu, face: &Face, glyph: u32) -> Result<usize> {
        let known = |emoji: &Emoji| emoji.glyph == glyph && emoji.face == *face;
        if let Some(index) = self.0.iter().position(known) {
            return Ok(index);
        }
        let picture = match face.picture(glyph) {
            Some(picture) => {
                let size = Size::new(picture.width, picture.height);
                let stride = picture.width as usize * Format::Rgba8.bytes_per_pixel();
                let texture = gpu.upload_texture(
                    Purpose::Source,
                    size,
                    Format::Rgba8,
                    &picture.pixels,
                    stride,
                )?;
                let place = EmojiPlace {
                    left: picture.left,
                    top: picture.top,
                    size: [picture.width as f32, picture.height as f32],
                    pixels_per_em: picture.pixels_per_em,
                };
                Some((texture, place))
            }
            None => None,
        };
        self.0.push(Emoji {
            face: face.clone(),
            glyph,
            picture,
        });
        Ok(self.0.len() - 1)
    }
}
