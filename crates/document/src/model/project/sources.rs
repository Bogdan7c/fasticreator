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
//! этого отказа показывает интерфейс.
//!
//! Ссылки на источник считаются по документу, а не по кэшу: клип хранит `MediaId`,
//! поэтому ответ всегда соответствует текущему монтажу.

// Импортируем причину отказа модели: добавление источника проверяется конструктором.
use crate::file_stamp::ContentMark;
use crate::model::error::ModelError;
// Импортируем устойчивые идентификаторы: адресация идёт значениями.
use crate::model::ids::{ClipId, MediaId, TrackId};
// Импортируем вид содержимого, описание источника, политику удаления и план удаления.
use crate::model::media::{
    FileContent, KnownContent, MediaKind, MediaOpError, MediaRemovalPlan, MediaRemovalPolicy,
    MediaSource, MediaSourceSpec, MediaStreams, UsedMaterial,
};
use crate::model::physics::Physics;
use crate::model::simulation::Simulation;
use crate::model::time::Time;
// Импортируем вид дорожки: он решает, какой вид дорожки нужен новому клипу.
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
    pub(crate) fn add_source(&mut self, spec: MediaSourceSpec) -> Result<MediaId, ModelError> {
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
        let source = source.with_content(KnownContent::imported(spec.mark()));
        // Кладём источник в реестр документа.
        self.media.add(source)?;
        // Возвращаем идентификатор для привязки клипов.
        Ok(id)
    }

    // Перепривязываем отсутствующий (или перенесённый) source к новому выбранному файлу.
    // Потоки, geometry и длительность не подменяются именем файла: эта команда честно меняет path.
    pub(crate) fn relink_media_source(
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

    /// Файл источника переписали под прежним именем. Клипы остаются как были: их не двигают и не режут. Поэтому материала в источнике считается не меньше, чем они берут, даже
    /// если файл стал короче или потерял звук: недостающее просто пусто, а сам документ остаётся верным. Сколько в файле на самом деле, говорит тот, кто его читал.
    pub(crate) fn renew_media_source(
        &mut self,
        media: MediaId,
        found: Option<FileContent>,
    ) -> Result<EditOutcome, MediaOpError> {
        let source = self.media.get_mut(media);
        source.ok_or(MediaOpError::SourceNotFound)?.renew(found);
        self.cover_used_material(media);
        Ok(EditOutcome::Changed)
    }

    /// Записывает примету содержимого файла, которой в проекте ещё не было. Сам файл не меняли, и посчитанное по нему остаётся верным.
    pub(crate) fn recognize_media_source(
        &mut self,
        media: MediaId,
        mark: ContentMark,
    ) -> Result<EditOutcome, MediaOpError> {
        let source = self.media.get_mut(media);
        let source = source.ok_or(MediaOpError::SourceNotFound)?;
        Ok(if source.recognize(mark) {
            EditOutcome::Changed
        } else {
            EditOutcome::Unchanged
        })
    }

    /// Источники, файл которых с тех пор стал другим, хотя путь мог остаться прежним. В отличия документа ревизия файла не входит: проект от этого не меняется.
    pub fn files_rewritten_since(&self, before: &Self) -> Vec<MediaId> {
        self.sources_unlike(before, |known, now| {
            known.content_key() != now.content_key()
        })
    }

    /// Источники, о содержимом которых с тех пор узнали новое: сняли первую примету или застали другую. В отличиях документа этого тоже нет: сам проект прежний.
    pub fn contents_seen_since(&self, before: &Self) -> Vec<MediaId> {
        self.sources_unlike(before, |known, now| {
            known.content_mark() != now.content_mark()
        })
    }

    /// Источники, которые были и прежде, но с тех пор `differ`: первым ей дают прежний.
    fn sources_unlike(
        &self,
        before: &Self,
        differ: impl Fn(&MediaSource, &MediaSource) -> bool,
    ) -> Vec<MediaId> {
        if self.media.is_same(&before.media) {
            return Vec::new();
        }
        let sources = self.media_sources().iter().enumerate();
        let unlike = sources.filter(|(place, source)| {
            // Чаще всего он на том же месте, и искать его по всей библиотеке незачем.
            let same = before.media_sources().get(*place);
            let same = same.filter(|known| known.id() == source.id());
            let known = same.or_else(|| before.media_source(source.id()));
            known.is_some_and(|known| differ(known, source))
        });
        unlike.map(|(_, source)| source.id()).collect()
    }

    /// Материал источника достаёт до конца каждого клипа, который его берёт.
    fn cover_used_material(&mut self, media: MediaId) {
        let used = self.used_material(media);
        if let Some(source) = self.media.get_mut(media) {
            source.reaches(used);
        }
    }

    /// Сколько материала источника берут его клипы во всех монтажах и видах графики.
    fn used_material(&self, media: MediaId) -> UsedMaterial {
        let is_still = self.media_source(media).is_some_and(MediaSource::is_still);
        let clips = self.clips_everywhere().chain(self.look_clips());
        let clips = clips.filter(|clip| clip.media_source() == Some(media));
        let nothing = UsedMaterial {
            until: Time::ZERO,
            streams: MediaStreams {
                video: false,
                audio: false,
            },
        };
        clips.fold(nothing, |used, clip| UsedMaterial {
            // Клип картинки длиной файла не ограничен.
            until: if is_still {
                used.until
            } else {
                used.until.max(clip.source_range().end())
            },
            streams: MediaStreams {
                video: used.streams.video || clip.stream() == MediaKind::Video,
                audio: used.streams.audio || clip.stream() == MediaKind::Audio,
            },
        })
    }

    /// После слияния клипы могли взять больше, чем осталось в файле: один укорачивал клип, пока файл был длинным, а файл с тех пор переписали короче. Монтаж от этого не
    /// портится: лишнее пусто, как и в [`Self::renew_media_source`].
    pub(super) fn cover_shrunk_files(&mut self, sides: [&Self; 2]) {
        let has_less = |source: &MediaSource| {
            sides.iter().any(|side| {
                let known = side.media_source(source.id());
                known.is_some_and(|known| {
                    let (had, has) = (known.streams(), source.streams());
                    let is_poorer = (had.video && !has.video) || (had.audio && !has.audio);
                    is_poorer || known.duration() > source.duration()
                })
            })
        };
        let shrunk: Vec<MediaId> = self
            .media_sources()
            .iter()
            .filter(|source| has_less(source))
            .map(MediaSource::id)
            .collect();
        for media in shrunk {
            self.cover_used_material(media);
        }
    }

    // Перечисляем клипы, которые берут материал из этого источника.
    //
    // Порядок — порядок дорожек и клипов в документе: интерфейс называет их пользователю
    // и не должен зависеть от случайного порядка обхода.
    pub fn clips_using_media(&self, media: MediaId) -> Vec<ClipId> {
        // Источник держат и клипы внутри составных клипов, открыты они или нет.
        self.clips_everywhere()
            .chain(self.look_clips())
            .filter(|clip| {
                // Копия графики держит и картинку, которую поставила у себя.
                let outside = clip.outside().into_iter();
                let mut pictures = outside.flat_map(|outside| outside.pictures().values());
                let particle = clip.simulation().and_then(Simulation::media);
                let hit = clip.physics().and_then(Physics::sound);
                [clip.media_source(), particle, hit].contains(&Some(media))
                    || pictures.any(|own| *own == media)
            })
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
    pub(crate) fn remove_media_source(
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
    pub(crate) fn insert_clip_on_new_track(
        &mut self,
        // Описание нового клипа: содержимое, диапазон и скорость.
        spec: ClipSpec,
        place: NewTrackPlace,
    ) -> Result<(TrackId, ClipId), ClipOpError> {
        // Вид материала задаёт вид дорожки: видео, звук и текст живут на разных дорожках.
        let kind = self.seating_of_spec(&spec)?.home();
        let track_id = self.add_track_at(kind, place)?;
        // Ставим клип на новую дорожку теми же проверками, что и любая вставка.
        match self.add_clip(track_id, spec) {
            // Клип встал: дорожка и клип описаны вместе.
            Ok(clip) => Ok((track_id, clip)),
            // Клип не встал: убираем созданную дорожку, чтобы не оставлять мусор.
            Err(error) => {
                // Удаляем дорожку по идентификатору: она пуста, клипов в ней нет.
                self.tracks_mut().retain(|track| track.id() != track_id);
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
        self.tracks_mut()
            .insert(position, Track::new(track, kind, &name));
        Ok(track)
    }
}
