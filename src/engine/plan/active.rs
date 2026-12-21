//! Активные монтажные экземпляры. Интервалы принадлежат модели, порядок — плану.
use super::track::PlaybackClip;
use super::{PlaybackPlan, PlaybackTrack};
use crate::model::clip_style::ClipStyle;
use crate::model::time::Time;

/// Один экземпляр, а не один MediaId: trim/speed и ключи принадлежат clip.
/// Shared references дают потребителю все исходные параметры без mutable документа.
#[derive(Debug)]
pub struct ActiveInstance<'plan> {
    track: &'plan PlaybackTrack,
    clip: &'plan PlaybackClip,
    evaluated_style: ClipStyle,
}

impl<'plan> ActiveInstance<'plan> {
    fn at(track: &'plan PlaybackTrack, clip: &'plan PlaybackClip, at: Time) -> Self {
        Self {
            track,
            clip,
            // Единственный evaluator уже принадлежит Clip модели; owned input
            // S04 сохраняет его без второй реализации Hold/Linear.
            evaluated_style: clip.evaluated_style_at(at),
        }
    }

    pub fn track(&self) -> &'plan PlaybackTrack {
        self.track
    }

    pub fn clip(&self) -> &'plan PlaybackClip {
        self.clip
    }

    pub fn evaluated_style(&self) -> &ClipStyle {
        &self.evaluated_style
    }
}

impl PlaybackPlan {
    /// Видимые visual instances снизу вверх, как существующий preview compositor.
    /// Внутри дорожки сохраняется порядок clips, включая overlap. Конец интервала
    /// исключён: соседние split clips не становятся одновременно активными.
    /// Mute визуальной дорожки не скрывает изображение.
    pub fn active_visual_at(&self, at: Time) -> impl Iterator<Item = ActiveInstance<'_>> {
        self.visual()
            .tracks()
            .iter()
            .rev()
            .filter(|track| track.contributes_to_output())
            .flat_map(move |track| {
                track
                    .clips()
                    .iter()
                    .filter(move |clip| clip.timeline().contains(at))
                    .map(move |clip| ActiveInstance::at(track, clip, at))
            })
    }

    /// Не muted audio instances в порядке документа. Visibility управляет только
    /// изображением и не заменяет mute звука. Video stream не порождает скрытый
    /// audio instance: используется отдельная audio ветвь с выбранными потоками.
    pub fn active_audio_at(&self, at: Time) -> impl Iterator<Item = ActiveInstance<'_>> {
        self.audio()
            .tracks()
            .iter()
            .filter(|track| track.contributes_to_output())
            .flat_map(move |track| {
                track
                    .clips()
                    .iter()
                    .filter(move |clip| clip.timeline().contains(at))
                    .map(move |clip| ActiveInstance::at(track, clip, at))
            })
    }
}
