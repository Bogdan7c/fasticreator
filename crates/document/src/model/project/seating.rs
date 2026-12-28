//! На каких дорожках клипу место.
//!
//! Нарисованное в редакторе лежит на дорожках титров, выше любой съёмки, и графика, сложенная из такого, —
//! тоже: иначе она провалилась бы под то, над чем её детали лежали.
use super::{Clip, ClipContent, ClipOpError, ClipSpec, Material, Project, TrackKind};
use crate::model::{ids::CompoundId, media::MediaKind};

/// Вид дорожки, куда клип встаёт сам, и виды, на которые его можно положить.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seating {
    home: TrackKind,
    /// Картинка составного клипа может лежать и среди титров, и среди видео. Правило не смотрит, что у
    /// неё внутри: туда потом положат другое, а проект всё равно обязан открыться.
    is_compound_picture: bool,
}

impl Seating {
    /// Клип без источника: титр, фигура, группа.
    pub const TITLES: Self = Self::only(TrackKind::Text);

    const fn only(home: TrackKind) -> Self {
        Self {
            home,
            is_compound_picture: false,
        }
    }

    /// Место для потока файла или слоя эффектов.
    pub const fn of_stream(stream: MediaKind) -> Self {
        Self::only(match stream {
            MediaKind::Video => TrackKind::Video,
            MediaKind::Audio => TrackKind::Audio,
        })
    }

    pub const fn home(self) -> TrackKind {
        self.home
    }

    pub fn accepts(self, track: TrackKind) -> bool {
        track == self.home || (self.is_compound_picture && track != TrackKind::Audio)
    }
}

impl Project {
    pub fn seating_of(&self, clip: &Clip) -> Result<Seating, ClipOpError> {
        self.seating_of_content(clip.content(), clip.stream())
    }

    pub(super) fn seating_of_spec(&self, spec: &ClipSpec) -> Result<Seating, ClipOpError> {
        self.seating_of_content(&spec.content, spec.stream())
    }

    /// Место для материала библиотеки: у файла с картинкой и звуком — для картинки.
    pub fn seating_of_material(&self, material: Material, stream: MediaKind) -> Seating {
        match material {
            Material::Media(_) => Seating::of_stream(stream),
            Material::Compound(compound) => self.seating_of_compound(compound, stream),
        }
    }

    fn seating_of_content(
        &self,
        content: &ClipContent,
        stream: MediaKind,
    ) -> Result<Seating, ClipOpError> {
        match content {
            ClipContent::Media(media) => {
                let source = self.media_source(*media);
                let source = source.ok_or(ClipOpError::MediaSourceNotFound)?;
                // У звукового файла нет кадров, и взять их у него нельзя.
                if !source.streams().has(stream) {
                    return Err(ClipOpError::StreamNotInSource);
                }
                Ok(Seating::of_stream(stream))
            }
            // Слой живёт на дорожке того, что он меняет.
            ClipContent::Adjustment => Ok(Seating::of_stream(stream)),
            ClipContent::Compound(compound) => Ok(self.seating_of_compound(*compound, stream)),
            ClipContent::Instrument(_) => Ok(Seating::of_stream(MediaKind::Audio)),
            ClipContent::Text { .. }
            | ClipContent::Shape(_)
            | ClipContent::Simulation(_)
            | ClipContent::Matter
            | ClipContent::Group { .. }
            | ClipContent::Force => Ok(Seating::TITLES),
        }
    }

    fn seating_of_compound(&self, compound: CompoundId, stream: MediaKind) -> Seating {
        if stream == MediaKind::Audio {
            return Seating::of_stream(stream);
        }
        Seating {
            home: if self.is_graphic(compound) {
                TrackKind::Text
            } else {
                TrackKind::Video
            },
            is_compound_picture: true,
        }
    }
}
