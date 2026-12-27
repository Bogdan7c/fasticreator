//! Правка под мышью: просмотр показывает её до щелчка. В документ и историю она не попадает.
use super::blend::BlendPreview;
use crate::editor::{self, EditorCommand};
use crate::model::motion::MotionKind;
use crate::model::{
    creative::EffectKind,
    ids::ClipId,
    knowledge::Knowledge,
    media::{MediaContentKey, MediaKind},
    project::{ClipOpError, Project},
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

    /// Файлы, которые надо прослушать, чтобы примерка пошла под звук.
    pub fn unheard_sounds(&self, project: &Project, knowledge: &Knowledge) -> Vec<MediaContentKey> {
        let Self::Motion(parts) = self else {
            return Vec::new();
        };
        let ears = parts
            .iter()
            .filter_map(|(clip, kind, _)| Some((*clip, kind.ear()?)));
        ears.flat_map(|(clip, ear)| project.unheard_by(clip, ear, knowledge))
            .collect()
    }

    /// Документ, каким он станет после щелчка.
    pub fn applied_to(&self, project: &Project, knowledge: &Knowledge) -> Project {
        let mut project = project.clone();
        match self {
            Self::Blend(preview) => {
                for id in &preview.clips {
                    let Some(clip) = project.clip(*id) else {
                        continue;
                    };
                    let mut style = clip.style().clone();
                    style.blend = preview.mode;
                    // Запертый клип останется прежним: у него и список закрыт.
                    if let Err(error) = project.set_clip_style(*id, style, knowledge) {
                        eprintln!("Blend preview: {error:?}");
                    }
                }
            }
            Self::Titles(edits) => {
                for (clip, edit) in edits {
                    if let Err(error) = project.edit_clip_text(*clip, edit.clone(), knowledge) {
                        eprintln!("Title preview: {error:?}");
                    }
                }
            }
            Self::Motion(parts) => {
                for (clip, kind, ahead) in parts {
                    project.show_only_motion(*clip, kind.clone(), *ahead, knowledge);
                }
            }
            Self::NewEffect { effect, place } => {
                if let Err(error) = place.put(&mut project, effect.clone()) {
                    eprintln!("Effect preview: {error:?}");
                }
            }
            Self::ForTracking { unmasked, hidden } => {
                for clip in unmasked {
                    project.unmask_for_preview(*clip);
                }
                if let Some(clip) = hidden {
                    project.hide_for_preview(*clip);
                }
            }
            Self::Revealed { clip, share } => {
                project.reveal_for_preview(*clip, *share);
            }
            Self::Edit(command) => {
                let basis = editor::Basis::AsShown(knowledge);
                if let Err(error) = editor::apply_to(&mut project, (**command).clone(), basis) {
                    eprintln!("Preview: {error:?}");
                }
            }
        }
        project.tie_together(knowledge);
        project
    }
}

impl PreviewPlace {
    fn put(self, project: &mut Project, effect: EffectKind) -> Result<(), ClipOpError> {
        match self {
            Self::Clip(clip) => project.add_clip_effect(clip, effect).map(drop),
            Self::WholePicture => {
                // У пустого монтажа показывать не на чем.
                let Ok(range) = TimeRange::new(Time::ZERO, project.content_duration()) else {
                    return Ok(());
                };
                let place = project.layer_place(MediaKind::Video, range, None)?;
                project.insert_effect_layer(effect, range, place).map(drop)
            }
        }
    }
}
