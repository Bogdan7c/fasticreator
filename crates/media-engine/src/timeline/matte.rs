//! Клип виден только там, где есть картинка другого: видео внутри букв, титр в форме логотипа.
use super::{Material, MediaRange, MediaTime, Timeline, VisualContent, VisualTrack};

/// Что в картинке-маске считать «есть».
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MatteReading {
    /// Непрозрачность.
    Shape,
    /// Яркость, какой её видно на экране.
    Brightness,
}

/// Картинка-маска. Её клипы едут вместе с тем, кого вырезают: на своих дорожках их может и не быть.
#[derive(Clone, Debug)]
pub struct LayerMatte {
    /// Снизу вверх, как дорожки монтажа.
    pub tracks: Vec<VisualTrack>,
    pub reading: MatteReading,
    /// Видно, наоборот, всё, кроме маски.
    pub is_inverted: bool,
}

impl Timeline {
    /// Дорожки монтажа вместе с картинками-масками и картинками частиц. Составные клипы сюда не раскрыты.
    pub(crate) fn drawn_tracks(&self) -> Vec<&VisualTrack> {
        self.drawn_tracks_from(0)
    }

    /// То же без `lowest` нижних дорожек монтажа и их масок.
    pub(crate) fn drawn_tracks_from(&self, lowest: usize) -> Vec<&VisualTrack> {
        let mut found: Vec<&VisualTrack> = self.visual_tracks.iter().skip(lowest).collect();
        let mut next = 0;
        while let Some(track) = found.get(next).copied() {
            next += 1;
            for clip in &track.clips {
                found.extend(clip.matte.iter().flat_map(|matte| &matte.tracks));
                if let VisualContent::Dust(dust) = &clip.content {
                    found.extend(dust.neighbours().all());
                }
            }
        }
        found
    }

    /// Есть ли в отрезке клипы, файлов которых нет на месте, — в том числе внутри составных и среди
    /// масок.
    pub(crate) fn loses_clips(&self, range: MediaRange) -> bool {
        let tracks = self.drawn_tracks();
        tracks.into_iter().any(|track| track.loses_clip_in(range))
    }
}

impl VisualTrack {
    /// Есть ли на дорожке клип, который не нарисовать: файла нет на месте.
    pub(crate) fn loses_clip_in(&self, range: MediaRange) -> bool {
        let mut clips = self
            .clips
            .iter()
            .filter(|clip| clip.range.intersects(range));
        clips.any(|clip| match &clip.content {
            VisualContent::Missing => true,
            VisualContent::Media(segment) => match &segment.material {
                Material::File(_) | Material::Silence => false,
                // Какая часть содержимого видна, здесь неважно: потерянный файл всё равно найдётся
                // при показе, а молча пропустить его нельзя.
                Material::Montage(inner) => {
                    inner.loses_clips(MediaRange::new(MediaTime::ZERO, inner.duration))
                }
            },
            VisualContent::Text(_)
            | VisualContent::Plate(_)
            | VisualContent::Shape(_)
            | VisualContent::Dust(_)
            | VisualContent::Matter(_)
            | VisualContent::Adjustment => false,
        })
    }
}
