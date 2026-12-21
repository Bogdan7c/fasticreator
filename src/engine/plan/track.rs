//! Owned экземпляры клипов и порядок дорожек без editing APIs и lazy caches.
use crate::model::clip_style::ClipStyle;
use crate::model::creative::{EffectStack, TextPresentation};
use crate::model::ids::{ClipId, TrackId};
use crate::model::keyframe::ClipKeyframes;
use crate::model::media::MediaKind;
use crate::model::project::{Clip, ClipContent, Speed, Track, TrackKind};
use crate::model::time::{Time, TimeRange};

/// Текст не заявляет несуществующий video stream, в отличие от legacy Clip::stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectedStream {
    Media(MediaKind),
    GeneratedText,
}

/// Копия валидированного клипа. Приватный Clip не выдаётся наружу: API снимка
/// не зависит от будущего появления команд редактирования в доменной модели.
#[derive(Debug, Clone, PartialEq)]
pub struct PlaybackClip {
    clip: Clip,
}

/// Порядок слоя — индекс дорожки в документе до разделения visual/audio.
/// Visible/muted сохраняются независимо: snapshot ничего молча не исключает.
#[derive(Debug, Clone, PartialEq)]
pub struct PlaybackTrack {
    id: TrackId,
    kind: TrackKind,
    name: String,
    layer_order: usize,
    visible: bool,
    muted: bool,
    clips: Vec<PlaybackClip>,
}

impl PlaybackTrack {
    pub(super) fn snapshot(track: &Track, layer_order: usize) -> Self {
        Self {
            id: track.id(),
            kind: track.kind(),
            name: track.name().to_owned(),
            layer_order,
            visible: track.visible(),
            muted: track.muted(),
            clips: track
                .clips()
                .iter()
                .cloned()
                .map(|clip| PlaybackClip { clip })
                .collect(),
        }
    }
    /// Устойчивый адрес дорожки.
    pub fn id(&self) -> TrackId {
        self.id
    }
    /// Видео, текст или звук.
    pub fn kind(&self) -> TrackKind {
        self.kind
    }
    /// Подпись для диагностики исполнителя.
    pub fn name(&self) -> &str {
        &self.name
    }
    /// Исходный порядок, совпадающий с порядком документа, а не обратный z-index.
    pub fn layer_order(&self) -> usize {
        self.layer_order
    }
    /// Состояние показа дорожки.
    pub fn visible(&self) -> bool {
        self.visible
    }
    /// Состояние отключения звука дорожки.
    pub fn muted(&self) -> bool {
        self.muted
    }

    /// Единое правило участия в output: visible управляет video/text,
    /// mute управляет audio. «Глаз» звуковой дорожки не выключает её звук.
    /// Queries и capability report используют одну и ту же семантику.
    pub fn contributes_to_output(&self) -> bool {
        match self.kind {
            TrackKind::Video | TrackKind::Text => self.visible,
            TrackKind::Audio => !self.muted,
        }
    }
    /// Все экземпляры, включая overlaps; одинаковый MediaId не объединяет clips.
    pub fn clips(&self) -> &[PlaybackClip] {
        &self.clips
    }
}

impl PlaybackClip {
    /// Устойчивый адрес отдельного монтажного экземпляра.
    pub fn id(&self) -> ClipId {
        self.clip.id()
    }
    /// Подпись экземпляра.
    pub fn name(&self) -> &str {
        self.clip.name()
    }
    /// Ссылка на source либо полный текст без потерь.
    pub fn content(&self) -> &ClipContent {
        self.clip.content()
    }
    /// Выбранный stream существует только для media clips.
    pub fn selected_stream(&self) -> SelectedStream {
        match self.clip.content() {
            ClipContent::Media(_) => SelectedStream::Media(self.clip.stream()),
            ClipContent::Text { .. } => SelectedStream::GeneratedText,
        }
    }
    /// Полуоткрытый монтажный интервал.
    pub fn timeline(&self) -> TimeRange {
        self.clip.timeline()
    }
    /// Общая с моделью граница project/source time; не читает изменяемый документ.
    pub fn time_mapping(&self) -> crate::model::time::mapping::ClipTimeMapping {
        crate::model::time::mapping::ClipTimeMapping::new(
            self.timeline(),
            crate::model::time::mapping::SourceTime::new(self.source_start()),
            self.speed(),
        )
    }
    /// Начало trim в исходном материале.
    pub fn source_start(&self) -> Time {
        self.clip.source_start()
    }
    /// Точная rational speed, без перевода в float.
    pub fn speed(&self) -> Speed {
        self.clip.speed()
    }
    /// Обе оси scale, crop и все базовые visual/audio параметры модели.
    pub fn style(&self) -> &ClipStyle {
        self.clip.style()
    }
    /// Все clip-local ключи и interpolation, без предварительного sampling.
    pub fn keyframes(&self) -> &ClipKeyframes {
        self.clip.keyframes()
    }
    /// Оформление title/subtitle и его origin; для media отсутствует.
    pub fn text_presentation(&self) -> Option<TextPresentation> {
        self.clip.text_presentation()
    }
    /// Ordered stack с IDs, enabled-state и неизвестными видами.
    pub fn effects(&self) -> &EffectStack {
        self.clip.effects()
    }
    /// Делегируем единственному evaluator модели; Hold/Linear не копируются.
    pub fn evaluated_style_at(&self, project_time: Time) -> ClipStyle {
        self.clip.evaluated_style_at(project_time)
    }
}
