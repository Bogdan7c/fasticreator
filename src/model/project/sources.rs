//! Работа с медиаисточниками документа: кто их использует и как они уходят из проекта.
//!
//! Источник живёт в документе отдельно от клипов, поэтому удаление источника — вопрос
//! не одного объекта, а всей библиотеки: на материал могут ссылаться клипы на нескольких
//! дорожках. Здесь живут два ответа модели:
//!
//! 1. [`Project::clips_using_media`] — точный список клипов, которые берут материал отсюда;
//! 2. [`Project::plan_media_removal`] — итог проверки перед удалением, читаемый интерфейсом.
//!
//! Что делать с занятым источником, решает **политика** ([`MediaRemovalPolicy`]), а не панель:
//! так поведение удаления меняется в одном месте, а не в каждом вызывающем коде. Пока политика
//! одна — безопасный отказ: источник, который держат клипы, из библиотеки не уходит, и объяснение
//! этого отказа показывает интерфейс. Оригинал в этом случае предупреждает, что материал
//! используется, но что именно он удаляет, установить не удалось; разрушительное поведение
//! по догадке здесь не выбирается.
//!
//! Ссылки на источник считаются по документу, а не по кэшу: клип хранит `MediaId`,
//! поэтому ответ всегда соответствует текущему монтажу.

// Импортируем причину отказа модели: добавление источника проверяется конструктором.
use crate::model::error::ModelError;
// Импортируем устойчивые идентификаторы: адресация идёт значениями.
use crate::model::ids::{ClipId, MediaId, TrackId};
// Импортируем вид содержимого, описание источника, политику удаления и план удаления.
use crate::model::media::{
    MediaKind, MediaOpError, MediaRemovalPlan, MediaRemovalPolicy, MediaSource, MediaSourceSpec,
};
// Импортируем вид дорожки: он решает, какой вид дорожки нужен новому клипу.
use super::placement::track_kind_for;
// Импортируем типы владельца документа из родительского модуля.
use super::{ClipOpError, ClipSpec, EditOutcome, NewTrackPlace, Project, Track, TrackKind};

// Итог удаления источника: что ушло из документа.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaRemovalOutcome {
    // Идентификатор удалённого источника.
    pub media: MediaId,
    // Клипы, которые ушли вместе с ним: сегодня их не бывает, но описание честное.
    pub clips: Vec<ClipId>,
}

// Реализация работы документа с источниками.
impl Project {
    // Добавляем медиаисточник по описанию и отдаём его идентификатор.
    //
    // Единственный вход для источника, пришедшего извне: имя, вид, длительность и путь
    // проверяются конструктором источника, а идентификатор выдаёт владелец документа.
    pub fn add_source(&mut self, spec: MediaSourceSpec) -> Result<MediaId, ModelError> {
        // Выдаём идентификатор источнику: номер не зависит от позиции в списке.
        let id = self.ids.media();
        // Собираем источник с проверкой имени и длительности.
        let built = MediaSource::new(id, spec.name(), spec.streams(), spec.duration())?;
        let built = if spec.is_still() {
            built.into_still_image()
        } else {
            built
        };
        // Геометрия разрешена только у источника с видеопотоком.
        let built = match spec.frame_size() {
            // Подтверждённый размер сохраняется вместе с источником.
            Some(frame_size) => built.with_frame_size(frame_size)?,
            // Старые и тестовые источники сохраняют неизвестную геометрию.
            None => built,
        };
        let built = built.with_color(spec.color());
        let built = match spec.frame_rate() {
            Some(frame_rate) => built.with_frame_rate(frame_rate),
            None => built,
        };
        // Путь ставится отдельным шагом: он появляется только у источника из файла.
        let source = match spec.asset_path() {
            // Путь записан: он проверяется и попадает в документ вместе с источником.
            Some(path) => built.with_asset_path(path)?,
            // Пути нет: источник описывает материал, файла у которого ещё нет.
            None => built,
        };
        // Кладём источник в реестр документа.
        self.media.add(source)?;
        // Возвращаем идентификатор для привязки клипов.
        Ok(id)
    }

    // Перепривязываем отсутствующий (или перенесённый) source к новому выбранному файлу.
    // Потоки, geometry и длительность не подменяются именем файла: эта команда честно меняет path.
    pub fn relink_media_source(
        &mut self,
        media: MediaId,
        path: &str,
    ) -> Result<EditOutcome, MediaOpError> {
        let source = self
            .media
            .get_mut(media)
            .ok_or(MediaOpError::SourceNotFound)?;
        source
            .relink_asset_path(path)
            .map(|changed| {
                if changed {
                    EditOutcome::Changed
                } else {
                    EditOutcome::Unchanged
                }
            })
            .map_err(|_| MediaOpError::EmptyAssetPath)
    }

    // Перечисляем клипы, которые берут материал из этого источника.
    //
    // Порядок — порядок дорожек и клипов в документе: интерфейс называет их пользователю
    // и не должен зависеть от случайного порядка обхода.
    pub fn clips_using_media(&self, media: MediaId) -> Vec<ClipId> {
        // Источник держат и клипы внутри составных клипов, открыты они или нет.
        self.clips_everywhere()
            .filter(|clip| clip.media_source() == Some(media))
            .map(|clip| clip.id())
            .collect()
    }

    // Проверяем, чем кончится удаление источника.
    //
    // Ответ не зависит от политики: он различает три разных состояния — источника нет,
    // источник свободен, источник занят клипами. Сливать «нет объекта» с «можно удалять»
    // нельзя: вызывающему коду важна разница между несуществующим ресурсом и разрешением.
    // Решение по занятому источнику принимает политика удаления, а интерфейс показывает причину.
    pub fn plan_media_removal(&self, media: MediaId) -> Result<MediaRemovalPlan, MediaOpError> {
        // Источника нет в документе: это отсутствующий ресурс, а не разрешённое удаление.
        if self.media_source(media).is_none() {
            // Отсутствие источника остаётся отдельным ответом.
            return Err(MediaOpError::SourceNotFound);
        }
        // Считаем клипы, которые держат этот материал.
        let clips = self.clips_using_media(media);
        // Разбираем результат: пустой список ссылок значит, что удаление пройдёт.
        Ok(if clips.is_empty() {
            // Источник свободен.
            MediaRemovalPlan::Free
        } else {
            // Источник занят: называем точный список клипов.
            MediaRemovalPlan::InUse { clips }
        })
    }

    // Убираем источник из документа по политике удаления.
    //
    // Проверки идут до записи: сначала существование источника, затем решение политики.
    // Отказ не оставляет частичных изменений, потому что меняется ровно одно поле — реестр.
    pub fn remove_media_source(
        &mut self,
        media: MediaId,
        policy: MediaRemovalPolicy,
    ) -> Result<MediaRemovalOutcome, MediaOpError> {
        // Спрашиваем документ, существует ли источник и кто его держит.
        let plan = self.plan_media_removal(media)?;
        // Политика решает, можно ли удалять занятый источник.
        if !plan.allows_removal(policy) {
            // Занятый источник остаётся в документе: монтаж не разрушается случайным удалением.
            return Err(MediaOpError::SourceInUse);
        }
        // Запоминаем клипы, которые держали источник: сегодня список пуст, но описание честное.
        let clips = plan.blocking_clips().to_vec();
        // Убираем источник из реестра.
        self.media.remove(media);
        self.speech_fixes.forget(media);
        self.forget_objects_of(media);
        // Отдаём описание того, что ушло из документа.
        Ok(MediaRemovalOutcome { media, clips })
    }

    // Ставим новый клип на новую дорожку и отдаём эту дорожку вместе с клипом.
    //
    // Так работает перенос карточки библиотеки на пустое место таймлайна: дорожка и клип —
    // одна правка, поэтому в истории остаётся одна запись, а отмена убирает и клип, и дорожку.
    // Вид дорожки задаёт материал клипа, имя — модель (как у любого нового объекта документа).
    pub fn insert_clip_on_new_track(
        &mut self,
        // Описание нового клипа: содержимое, диапазон и скорость.
        spec: ClipSpec,
        place: NewTrackPlace,
    ) -> Result<(TrackId, ClipId), ClipOpError> {
        // Вид материала задаёт вид дорожки: видео, звук и текст живут на разных дорожках.
        let kind = self.track_kind_for_spec(&spec)?;
        let track_id = self.add_track_at(kind, place)?;
        // Ставим клип на новую дорожку теми же проверками, что и любая вставка.
        match self.add_clip(track_id, spec) {
            // Клип встал: дорожка и клип описаны вместе.
            Ok(clip) => Ok((track_id, clip)),
            // Клип не встал: убираем созданную дорожку, чтобы не оставлять мусор.
            Err(error) => {
                // Удаляем дорожку по идентификатору: она пуста, клипов в ней нет.
                self.tracks.retain(|track| track.id() != track_id);
                // Отдаём причину отказа как есть.
                Err(error)
            }
        }
    }

    /// Заводит пустую дорожку на указанном месте; имя придумывает модель.
    pub(super) fn add_track_at(
        &mut self,
        kind: TrackKind,
        place: NewTrackPlace,
    ) -> Result<TrackId, ClipOpError> {
        let name = self.next_track_name(kind);
        let position = self.new_track_index(place)?;
        let track = self.ids.track();
        self.tracks.insert(position, Track::new(track, kind, &name));
        Ok(track)
    }

    // Узнаём вид дорожки, которая примет клип по описанию.
    //
    // Текстовое содержимое живёт на текстовой дорожке, материал — на дорожке своего вида.
    pub(super) fn track_kind_for_spec(&self, spec: &ClipSpec) -> Result<TrackKind, ClipOpError> {
        // Вид материала описания: у медиа это выбранный поток, у текста материала нет.
        match self.media_kind_for_spec(spec)? {
            // Медиаклип встаёт на дорожку своего потока тем же правилом, что и переезд.
            Some(kind) => Ok(track_kind_for(kind)),
            // Текст живёт только на текстовой дорожке.
            None => Ok(TrackKind::Text),
        }
    }

    // Отдаём вид дорожки для вида материала: одним правилом пользуются все команды.
    pub fn track_kind_for_media(kind: MediaKind) -> TrackKind {
        // Перевод один и тот же: он живёт в модуле размещения, а не в каждом вызывающем коде.
        track_kind_for(kind)
    }
}
