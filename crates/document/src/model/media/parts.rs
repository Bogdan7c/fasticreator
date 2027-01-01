//! Поля источника. Снаружи виден [`super::MediaSource`] — указатель на них.
use super::{
    MediaStreams,
    content::{ContentRevision, KnownContent},
};
use crate::model::{
    creative::EffectStack,
    difference::compares,
    ids::MediaId,
    settings::{FrameRate, FrameSize},
    source_color::SourceColor,
    time::Time,
    weight::weighs,
};

#[derive(Debug, Clone, PartialEq)]
pub struct MediaSource {
    // Устойчивый идентификатор источника внутри документа.
    pub(in crate::model::media) id: MediaId,
    // Имя источника для библиотеки и подписей.
    pub(in crate::model::media) name: String,
    // Потоки материала: что реально есть в файле.
    pub(in crate::model::media) streams: MediaStreams,
    // Длительность источника: сколько материала в нём есть вообще.
    pub(in crate::model::media) duration: Time,
    // Собственная геометрия видеопотока, если разбор её подтвердил.
    pub(in crate::model::media) frame_size: Option<FrameSize>,
    /// Средняя частота кадров видео, как её измерил разбор.
    pub(in crate::model::media) frame_rate: Option<FrameRate>,
    /// Неподвижная картинка: `duration` — лишь привычная длина её клипа, а не предел.
    pub(in crate::model::media) still: bool,
    pub(in crate::model::media) color: SourceColor,
    // Путь к файлу материала, записанный в документе.
    // Отсутствие пути значит «файл ещё не привязан»: это состояние документа, а не ошибка.
    pub(in crate::model::media) asset_path: Option<String>,
    // Ревизия содержимого: отличает одну привязку к файлу от другой.
    pub(in crate::model::media) revision: ContentRevision,
    pub(in crate::model::media) content: KnownContent,
    /// Общие правки файла: их получает каждый его клип, в том числе новый.
    pub(in crate::model::media) corrections: EffectStack,
}

weighs!(MediaSource {
    heap: [name, asset_path, corrections],
    lists: [],
    plain: [
        id, streams, duration, frame_size, frame_rate, still, color, content
    ],
    shared: [revision],
});

compares!(MediaSource {
    name, streams, duration, frame_size, frame_rate, still, color, asset_path, revision, content;
    id, corrections
});
