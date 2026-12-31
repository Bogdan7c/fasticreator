//! Правка под мышью: просмотр показывает её до щелчка. В документ и историю она не попадает.
use super::blend::BlendPreview;
use crate::editor::{EditorCommand, Rehearsal};
use crate::model::motion::MotionKind;
use std::sync::Arc;

use crate::model::{
    clip_style::StyleEdit,
    creative::{EffectKind, EffectPlacement},
    ear::SoundKey,
    ids::ClipId,
    knowledge::Knowledge,
    media::MediaKind,
    project::{Place, Project},
    text::TextEdit,
    time::{Time, TimeRange},
};

#[derive(Debug, Clone, PartialEq)]
pub enum LivePreview {
    Blend(BlendPreview),
    /// Шрифт или стиль титров.
    Titles(Vec<(ClipId, TextEdit)>),
    /// Эффект из библиотеки, который ещё никуда не положен.
    NewEffect {
        effect: EffectKind,
        place: PreviewPlace,
    },
    /// Любая правка: набор настроек эффекта, другая его версия, другой вид перехода.
    Edit(Box<EditorCommand>),
    /// Движение под мышью: клип показан в нужный миг, где бы ни стоял плеер. Время — насколько
    /// движение опережает плеер.
    Motion(Vec<(ClipId, MotionKind, Time)>),
    /// Кадр, на котором выбирают предмет: видно всё, что может им быть.
    ForTracking {
        /// Клипы целиком, без их масок: за краем маски предмета не видно.
        unmasked: Vec<ClipId>,
        /// Клип, который сейчас кладут: сам он закрывал бы поверхность, на которую ложится.
        hidden: Option<ClipId>,
    },
    /// Маски клипа поправляют: спрятанное ими проступает, чтобы было видно, что добавить.
    Revealed {
        clip: ClipId,
        /// Насколько видно спрятанное, от нуля до единицы.
        share: f32,
    },
    /// Не правка, а другая ветка проекта целиком.
    Variant(OtherVariant),
}

/// Ветка, какой её видно с места окна. Равны только одинаковые снимки: сверять их содержимое каждый кадр было бы дорого.
#[derive(Debug, Clone)]
pub struct OtherVariant(Arc<Project>);

impl OtherVariant {
    pub fn new(seen: &Arc<Project>) -> Self {
        Self(Arc::clone(seen))
    }
}

impl PartialEq for OtherVariant {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// На чём показать эффект из библиотеки.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewPlace {
    Clip(ClipId),
    /// Поверх всего монтажа. Место не зависит от курсора, и воспроизведение не пересобирает
    /// монтаж на каждом кадре.
    WholePicture,
}

impl LivePreview {
    /// Показывает ли он настоящие маски документа. Только по такому показу видно, какие из них считать: примерка
    /// под мышью меняется каждую секунду, а показ без масок ничего о них не говорит.
    pub const fn keeps_masks(&self) -> bool {
        matches!(self, Self::Revealed { .. })
    }

    /// Примеряют ли движение под звук.
    pub fn listens(&self) -> bool {
        matches!(self, Self::Motion(parts) if parts.iter().any(|(_, kind, _)| kind.ear().is_some()))
    }

    /// Файлы, которые надо прослушать, чтобы примерка пошла под звук.
    pub fn unheard_sounds(&self, project: &Project, knowledge: &Knowledge) -> Vec<SoundKey> {
        let Self::Motion(parts) = self else {
            return Vec::new();
        };
        let ears = parts
            .iter()
            .filter_map(|(clip, kind, _)| Some((*clip, kind.ear()?)));
        ears.flat_map(|(clip, ear)| project.unheard_by(clip, ear, knowledge))
            .collect()
    }

    /// Каким документ станет после щелчка, если смотреть из места `place`. Сам он при этом не меняется.
    pub fn applied_to(&self, document: &Project, place: Place, knowledge: &Knowledge) -> Project {
        if let Self::Variant(other) = self {
            return Project::clone(&other.0);
        }
        let commands = self.commands(document, place, knowledge);
        let tried = Rehearsal::of(document, place, commands, knowledge);
        for refused in tried.refused() {
            // Запертый клип останется прежним: у него и список закрыт.
            eprintln!("Preview: {refused:?}");
        }
        let seen = tried.seen(knowledge);
        match self {
            Self::Motion(parts) => seen.auditioning(parts, knowledge),
            Self::ForTracking { unmasked, hidden } => seen.unmasked(unmasked, *hidden, knowledge),
            Self::Revealed { clip, share } => seen.revealing(*clip, *share, knowledge),
            Self::Blend(_)
            | Self::Titles(_)
            | Self::NewEffect { .. }
            | Self::Edit(_)
            | Self::Variant(_) => seen,
        }
    }

    /// Те самые команды, которые отправит щелчок.
    fn commands(
        &self,
        document: &Project,
        place: Place,
        knowledge: &Knowledge,
    ) -> Vec<EditorCommand> {
        match self {
            Self::Blend(preview) => {
                let blended = preview
                    .clips
                    .iter()
                    .map(|clip| EditorCommand::EditClipStyle {
                        clip: *clip,
                        edits: vec![StyleEdit::Blend(preview.mode)],
                    });
                blended.collect()
            }
            Self::Titles(edits) => {
                let edits = edits.iter().cloned();
                let edits = edits.map(|(clip, edit)| EditorCommand::EditClipText { clip, edit });
                edits.collect()
            }
            Self::NewEffect { effect, place: on } => {
                let command = match document.seen_from(place, knowledge) {
                    Ok(seen) => on.command(&seen, effect.clone()),
                    Err(_) => None,
                };
                command.into_iter().collect()
            }
            Self::Edit(command) => vec![(**command).clone()],
            Self::Motion(_)
            | Self::ForTracking { .. }
            | Self::Revealed { .. }
            | Self::Variant(_) => Vec::new(),
        }
    }
}

impl PreviewPlace {
    fn command(self, document: &Project, effect: EffectKind) -> Option<EditorCommand> {
        match self {
            Self::Clip(clip) => Some(EditorCommand::AddClipEffect {
                clip,
                kind: effect,
                placement: EffectPlacement::Last,
            }),
            Self::WholePicture => {
                // У пустого монтажа показывать не на чем.
                let range = TimeRange::new(Time::ZERO, document.content_duration()).ok()?;
                let place = document.layer_place(MediaKind::Video, range, None).ok()?;
                Some(EditorCommand::AddEffectLayer {
                    effect,
                    range,
                    place,
                })
            }
        }
    }
}
