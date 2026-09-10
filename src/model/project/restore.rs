//! Сборка документа из внешнего описания.
//! Это единственный вход, через который документ появляется не из команд монтажа, а извне:
//! файл проекта приносит готовые идентификаторы, диапазоны и порядок объектов.
//! Поэтому здесь собраны все проверки, которые обычно делают команды владельца:
//! повторяющиеся идентификаторы, ссылки на отсутствующие источники, диапазоны и вид дорожки.
//! Частично разобранное описание документом не становится: при первой ошибке возвращается отказ.

// Импортируем стандартное множество: по нему видно, занят ли уже номер.
use std::collections::HashSet;

// Импортируем стиль клипа: описание приносит его целиком.
use crate::model::clip_style::ClipStyle;
// Импортируем причину отказа модели: сюда приходят отказы источников.
use crate::model::error::ModelError;
// Импортируем виды идентификаторов: причина отказа обязана называть вид объекта.
use crate::model::ids::{ClipId, IdAllocator, IdKind, MarkerId, MediaId, TrackId};
// Импортируем маркер линейки: он принадлежит документу, а не дорожке.
use crate::model::marker::{Marker, MarkerOpError};
// Импортируем источник и его реестр: уникальность источников держит реестр.
use crate::model::media::{MediaKind, MediaLibrary, MediaSource};
// Импортируем настройки проекта: они приходят уже проверенными.
use crate::model::settings::ProjectSettings;
// Импортируем точное время и полуоткрытые интервалы документа.
use crate::model::time::{Time, TimeRange};

// Импортируем типы документа, которые собираются из описания.
use super::{Clip, ClipContent, ClipOpError, Project, Speed, Track, TrackKind};
// Импортируем правило совместимости дорожки и материала: им пользуется и команда вставки клипа.
use super::editing::track_accepts_media_kind;

// Описание медиаисточника в прочитанном файле.
#[derive(Debug, Clone, PartialEq)]
pub struct SourceRestore {
    // Идентификатор, записанный в файле: он обязан остаться прежним.
    pub id: MediaId,
    // Имя источника для библиотеки.
    pub name: String,
    // Вид содержимого: видео или звук.
    pub kind: MediaKind,
    // Полная длительность материала.
    pub duration: Time,
    // Путь к файлу материала, если он записан в файле проекта.
    pub asset_path: Option<String>,
}

// Описание клипа в прочитанном файле.
#[derive(Debug, Clone, PartialEq)]
pub struct ClipRestore {
    // Устойчивый идентификатор клипа.
    pub id: ClipId,
    // Подпись клипа.
    pub name: String,
    // Содержимое: ссылка на источник или собственный текст проекта.
    pub content: ClipContent,
    // Диапазон клипа на таймлайне.
    pub timeline: TimeRange,
    // Точка входа в материал источника.
    pub source_start: Time,
    // Постоянная положительная скорость клипа.
    pub speed: Speed,
    // Внешний вид клипа: свойства инспектора.
    pub style: ClipStyle,
}

// Описание дорожки в прочитанном файле.
#[derive(Debug, Clone, PartialEq)]
pub struct TrackRestore {
    // Устойчивый идентификатор дорожки.
    pub id: TrackId,
    // Вид дорожки: видео, текст или звук.
    pub kind: TrackKind,
    // Подпись дорожки в заголовке.
    pub name: String,
    // Видимость дорожки на холсте.
    pub visible: bool,
    // Запрет правок клипов дорожки.
    pub locked: bool,
    // Приглушение звука дорожки.
    pub muted: bool,
    // Клипы дорожки: порядок в файле не важен, дорожка сама держит порядок по времени.
    pub clips: Vec<ClipRestore>,
}

// Описание маркера линейки в прочитанном файле.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MarkerRestore {
    // Устойчивый идентификатор маркера.
    pub id: MarkerId,
    // Время маркера на общей линейке.
    pub at: Time,
}

// Полное описание документа, прочитанного из файла.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectRestore {
    // Настройки проекта: размер кадра, частота кадров и звук.
    pub settings: ProjectSettings,
    // Источники документа.
    pub sources: Vec<SourceRestore>,
    // Дорожки документа вместе с клипами.
    pub tracks: Vec<TrackRestore>,
    // Маркеры линейки.
    pub markers: Vec<MarkerRestore>,
}

// Причины отказа при сборке документа из описания.
// Отказы модели, монтажа и маркеров переносятся сюда целиком: у документа один словарь причин.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestoreError {
    // Номер объекта равен нулю: такие номера документ не выдаёт.
    ZeroId {
        // Вид объекта, у которого найден нулевой номер.
        kind: IdKind,
    },
    // Один и тот же номер занят двумя объектами документа.
    DuplicateId {
        // Вид объекта, который пытался занять занятый номер.
        kind: IdKind,
        // Сам повторно использованный номер.
        value: u64,
    },
    // Источник не прошёл проверки модели: имя, длительность или путь.
    SourceRejected(ModelError),
    // Клип не прошёл проверки документа: ссылка, диапазон или вид дорожки.
    ClipRejected(ClipOpError),
    // Маркер не прошёл проверки линейки: отрицательное время или занятый кадр.
    MarkerRejected(MarkerOpError),
    // Свободных номеров идентификаторов больше нет.
    IdSpaceExhausted,
}

// Реализация сборки документа.
impl Project {
    // Собираем документ из описания, проверяя его целиком.
    // Проверки идут в том же порядке, что и монтаж: сначала источники, потом дорожки с клипами,
    // потом маркеры. Любая ошибка отменяет сборку: недособранный документ наружу не выходит.
    pub fn restore(parts: ProjectRestore) -> Result<Self, RestoreError> {
        // Запоминаем занятые номера: счётчик документа выдаёт номера всем видам объектов сразу.
        let mut used_ids: HashSet<u64> = HashSet::new();
        // Собираем реестр источников: клипы будут ссылаться на него.
        let mut media = MediaLibrary::default();
        // Проверяем и складываем источники.
        for source in parts.sources {
            // Номер источника обязан быть свободным и ненулевым.
            claim_id(IdKind::MediaSource, source.id.value(), &mut used_ids)?;
            // Собираем источник теми же конструкторами, что и команда добавления.
            let built = MediaSource::new(source.id, &source.name, source.kind, source.duration)
                // Отказ модели переносим в причину сборки.
                .map_err(RestoreError::SourceRejected)?;
            // Путь записываем только тогда, когда он был в файле.
            let built = match source.asset_path.as_deref() {
                // Пустой путь отклоняет сама модель источника.
                Some(path) => built
                    .with_asset_path(path)
                    .map_err(RestoreError::SourceRejected)?,
                // Источник без пути остаётся непривязанным к файлу.
                None => built,
            };
            // Кладём источник в реестр: повтор номера отсекает и сам реестр.
            media.add(built).map_err(RestoreError::SourceRejected)?;
        }
        // Собираем каркас дорожек без клипов: клипы проверяются уже собранным документом.
        let mut tracks = Vec::with_capacity(parts.tracks.len());
        // Проверяем и складываем дорожки с их состоянием.
        for track in &parts.tracks {
            // Номер дорожки обязан быть свободным и ненулевым.
            claim_id(IdKind::Track, track.id.value(), &mut used_ids)?;
            // Создаём пустую дорожку штатным конструктором.
            let mut built = Track::new(track.id, track.kind, &track.name);
            // Переносим состояние дорожки: видимость, блокировку и звук.
            built.visible = track.visible;
            built.locked = track.locked;
            built.muted = track.muted;
            // Дорожки стоят в документе в том порядке, в котором записаны в файле.
            tracks.push(built);
        }
        // Собираем документ без клипов и маркеров: он нужен проверкам клипов.
        let mut project = Self {
            // Настройки пришли из описания и уже проверены своими конструкторами.
            settings: parts.settings,
            // Источники документа.
            media,
            // Дорожки в порядке отображения.
            tracks,
            // Маркеров пока нет: они добавляются последними.
            markers: Vec::new(),
            // Счётчик поставим последним, когда будут известны все занятые номера.
            ids: IdAllocator::default(),
        };
        // Проверяем и раскладываем клипы по дорожкам.
        for (index, track) in parts.tracks.into_iter().enumerate() {
            // Вид дорожки нужен для проверки совместимости с материалом клипа.
            let track_kind = track.kind;
            // Разбираем клипы дорожки по одному.
            for clip in track.clips {
                // Номер клипа обязан быть свободным и ненулевым.
                claim_id(IdKind::Clip, clip.id.value(), &mut used_ids)?;
                // Собираем клип из описания.
                let built = Clip {
                    // Идентификатор остаётся тем, что был записан в файле.
                    id: clip.id,
                    // Подпись клипа.
                    name: clip.name,
                    // Содержимое: ссылка на источник или собственный текст.
                    content: clip.content,
                    // Диапазон на таймлайне проверен при построении интервала.
                    timeline: clip.timeline,
                    // Точка входа в материал.
                    source_start: clip.source_start,
                    // Постоянная скорость клипа.
                    speed: clip.speed,
                    // Свойства инспектора.
                    style: clip.style,
                };
                // Проверяем содержимое теми же правилами, что и команда вставки клипа.
                project
                    .validate_clip_content(&built)
                    .map_err(RestoreError::ClipRejected)?;
                // Узнаём вид материала клипа: у текста материала нет.
                let media_kind = project
                    .media_kind_of(&built)
                    .map_err(RestoreError::ClipRejected)?;
                // Дорожка обязана принимать материал такого вида.
                if !track_accepts_media_kind(track_kind, media_kind) {
                    // Отказ тот же, что и у команды: причина для пользователя одна.
                    return Err(RestoreError::ClipRejected(ClipOpError::TrackKindMismatch));
                }
                // Кладём клип на дорожку: порядок по времени держит сама дорожка.
                project.tracks[index].insert_clip(built);
            }
        }
        // Разбираем маркеры: они стоят в порядке времени и не делят один кадр проекта.
        for marker in parts.markers {
            // Номер маркера обязан быть свободным и ненулевым.
            claim_id(IdKind::Marker, marker.id.value(), &mut used_ids)?;
            // Отрицательного времени на линейке не существует.
            if marker.at.is_negative() {
                return Err(RestoreError::MarkerRejected(MarkerOpError::NegativeTime));
            }
            // Два маркера в одном кадре проекта неразличимы: отказываем честно.
            if project.marker_frame_taken(marker.at, None) {
                return Err(RestoreError::MarkerRejected(
                    MarkerOpError::DuplicateInFrame,
                ));
            }
            // Находим место маркера в порядке времени.
            let position = project.marker_position(marker.at);
            // Ставим маркер в найденное место.
            project
                .markers
                .insert(position, Marker::new(marker.id, marker.at));
        }
        // Продолжаем нумерацию после самого большого номера документа:
        // иначе новые объекты получили бы уже занятые номера.
        project.ids = IdAllocator::after(used_ids.iter().copied().max())
            // Исчерпание номеров — тоже отказ, а не молчаливое повторение значений.
            .ok_or(RestoreError::IdSpaceExhausted)?;
        // Отдаём собранный документ.
        Ok(project)
    }
}

// Занять номер за объектом: ноль и повтор запрещены.
fn claim_id(kind: IdKind, value: u64, used_ids: &mut HashSet<u64>) -> Result<(), RestoreError> {
    // Ноль зарезервирован: он никогда не был настоящим идентификатором.
    if value == 0 {
        return Err(RestoreError::ZeroId { kind });
    }
    // Повтор номера означает, что два объекта адресуются одинаково.
    if !used_ids.insert(value) {
        return Err(RestoreError::DuplicateId { kind, value });
    }
    // Номер свободен и занят этим объектом.
    Ok(())
}

// Тесты сборки документа из описания.
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    // Импортируем всё из родительского модуля.
    use super::*;
    // Импортируем точную дробь для скорости.
    use crate::model::rational::Rational;

    // Готовим описание источника длительностью в двадцать секунд.
    fn source_restore(id: u64) -> SourceRestore {
        // Собираем источник с заданным номером.
        SourceRestore {
            // Номер источника приходит из файла.
            id: MediaId::from_value(id),
            // Имя источника видно в библиотеке.
            name: "clip.mp4".to_string(),
            // Источник — видео.
            kind: MediaKind::Video,
            // Длительность двадцать секунд.
            duration: Time::try_from_secs_f64(20.0).unwrap(),
            // Путь запишем отдельным тестом.
            asset_path: None,
        }
    }

    // Готовим описание клипа на заданном отрезке таймлайна.
    fn clip_restore(id: u64, source: u64, start_secs: f64, end_secs: f64) -> ClipRestore {
        // Собираем описание медиаклипа.
        ClipRestore {
            // Номер клипа приходит из файла.
            id: ClipId::from_value(id),
            // Подпись клипа.
            name: "clip".to_string(),
            // Ссылка на источник материала.
            content: ClipContent::Media(MediaId::from_value(source)),
            // Диапазон на таймлайне: полуоткрытый интервал.
            timeline: TimeRange::new(
                Time::try_from_secs_f64(start_secs).unwrap(),
                Time::try_from_secs_f64(end_secs).unwrap(),
            )
            .unwrap(),
            // Материал начинается с начала источника.
            source_start: Time::ZERO,
            // Обычная скорость.
            speed: Speed::from_multiplier(1.0).unwrap(),
            // Свойства по умолчанию.
            style: ClipStyle::default(),
        }
    }

    // Готовим описание полного документа: один источник, одна видеодорожка с одним клипом.
    fn minimal_restore() -> ProjectRestore {
        // Собираем описание из трёх частей.
        ProjectRestore {
            // Настройки проекта по умолчанию.
            settings: ProjectSettings::default(),
            // Один источник.
            sources: vec![source_restore(1)],
            // Одна дорожка с клипом.
            tracks: vec![TrackRestore {
                // Номер дорожки.
                id: TrackId::from_value(2),
                // Видеодорожка принимает видеоматериал.
                kind: TrackKind::Video,
                // Подпись дорожки.
                name: "V1".to_string(),
                // Дорожка видима.
                visible: true,
                // Правки разрешены.
                locked: false,
                // Звук дорожки включён.
                muted: false,
                // Один клип на дорожке.
                clips: vec![clip_restore(3, 1, 0.0, 5.0)],
            }],
            // Маркеров нет.
            markers: Vec::new(),
        }
    }

    // Проверяем, что полное описание собирается в документ.
    #[test]
    // Тест успешной сборки.
    fn complete_description_builds_document() {
        // Собираем документ из корректного описания.
        let project = Project::restore(minimal_restore()).expect("описание должно собраться");
        // Документ знает свой источник.
        assert!(project.media_source(MediaId::from_value(1)).is_some());
        // Клип оказался на дорожке.
        assert_eq!(project.clip_count(), 1);
        // Длительность последовательности считается по клипу.
        assert_eq!(
            project.content_duration(),
            Time::try_from_secs_f64(5.0).unwrap()
        );
        // Идентификатор клипа сохранён из файла.
        assert!(project.clip(ClipId::from_value(3)).is_some());
    }

    // Проверяем, что путь к файлу материала переносится в документ.
    #[test]
    // Тест пути источника.
    fn asset_path_survives_reading() {
        // Описываем источник вместе с путём к файлу.
        let mut parts = minimal_restore();
        // Записываем путь в описание.
        parts.sources[0].asset_path = Some("/media/clip.mp4".to_string());
        // Собираем документ.
        let project = Project::restore(parts).expect("описание должно собраться");
        // Путь сохранён в источнике.
        assert_eq!(
            project
                .media_source(MediaId::from_value(1))
                .unwrap()
                .asset_path(),
            Some("/media/clip.mp4")
        );
    }

    // Проверяем, что пустой путь не превращается молча в отсутствие пути.
    #[test]
    // Тест пустого пути.
    fn empty_asset_path_is_rejected() {
        // Описываем источник с пустым путём.
        let mut parts = minimal_restore();
        // Путь состоит из пробелов: файла за ним нет.
        parts.sources[0].asset_path = Some("   ".to_string());
        // Сборка обязана отказать с причиной модели.
        assert_eq!(
            Project::restore(parts),
            Err(RestoreError::SourceRejected(ModelError::EmptyAssetPath))
        );
    }

    // Проверяем, что повтор номера отклоняется.
    #[test]
    // Тест повторяющихся идентификаторов.
    fn duplicate_ids_are_rejected() {
        // Дорожка и клип претендуют на один номер.
        let mut parts = minimal_restore();
        // Ставим клипу номер дорожки.
        parts.tracks[0].clips[0].id = ClipId::from_value(2);
        // Сборка обязана отказать.
        assert_eq!(
            Project::restore(parts),
            Err(RestoreError::DuplicateId {
                kind: IdKind::Clip,
                value: 2,
            })
        );
        // Второй источник с тем же номером тоже недопустим.
        let mut parts = minimal_restore();
        // Добавляем источник-двойник.
        parts.sources.push(source_restore(1));
        // Сборка обязана отказать.
        assert_eq!(
            Project::restore(parts),
            Err(RestoreError::DuplicateId {
                kind: IdKind::MediaSource,
                value: 1,
            })
        );
    }

    // Проверяем, что нулевой номер отклоняется.
    #[test]
    // Тест нулевого идентификатора.
    fn zero_id_is_rejected() {
        // Описываем дорожку с нулевым номером.
        let mut parts = minimal_restore();
        // Ноль не выдаётся документом.
        parts.tracks[0].id = TrackId::from_value(0);
        // Сборка обязана отказать.
        assert_eq!(
            Project::restore(parts),
            Err(RestoreError::ZeroId {
                kind: IdKind::Track,
            })
        );
    }

    // Проверяем, что ссылка на отсутствующий источник отклоняется.
    #[test]
    // Тест оборванной ссылки.
    fn dangling_media_reference_is_rejected() {
        // Клип ссылается на источник, которого нет в описании.
        let mut parts = minimal_restore();
        // Меняем ссылку клипа на несуществующий источник.
        parts.tracks[0].clips[0].content = ClipContent::Media(MediaId::from_value(77));
        // Сборка обязана отказать.
        assert_eq!(
            Project::restore(parts),
            Err(RestoreError::ClipRejected(ClipOpError::MediaSourceNotFound))
        );
    }

    // Проверяем, что клип не может забрать из источника больше, чем в нём есть.
    #[test]
    // Тест диапазона за пределами материала.
    fn source_range_beyond_media_is_rejected() {
        // Источник длится двадцать секунд, клип просит сорок.
        let mut parts = minimal_restore();
        // Диапазон клипа выходит за материал.
        parts.tracks[0].clips[0] = clip_restore(3, 1, 0.0, 40.0);
        // Сборка обязана отказать.
        assert_eq!(
            Project::restore(parts),
            Err(RestoreError::ClipRejected(
                ClipOpError::SourceRangeExceedsMedia
            ))
        );
    }

    // Проверяем, что текст не встаёт на видеодорожку.
    #[test]
    // Тест несовместимого вида содержимого.
    fn text_clip_on_video_track_is_rejected() {
        // Текстовый клип на видеодорожке смысла не имеет.
        let mut parts = minimal_restore();
        // Заменяем содержимое клипа на текст.
        parts.tracks[0].clips[0].content = ClipContent::Text {
            // Текст проекта.
            text: "hello".to_string(),
        };
        // Сборка обязана отказать.
        assert_eq!(
            Project::restore(parts),
            Err(RestoreError::ClipRejected(ClipOpError::TrackKindMismatch))
        );
    }

    // Проверяем, что порядок клипов восстанавливается по времени, а не по порядку в файле.
    #[test]
    // Тест порядка клипов.
    fn clips_are_sorted_by_time() {
        // В файле клипы идут в обратном порядке.
        let mut parts = minimal_restore();
        // Второй клип начинается раньше первого.
        parts.tracks[0].clips = vec![
            // Поздний клип записан первым.
            clip_restore(3, 1, 10.0, 15.0),
            // Ранний клип записан вторым.
            clip_restore(4, 1, 0.0, 5.0),
        ];
        // Собираем документ.
        let project = Project::restore(parts).expect("описание должно собраться");
        // Дорожка держит порядок по времени.
        let starts: Vec<i64> = project.tracks()[0]
            .clips()
            .iter()
            .map(|clip| clip.start().ticks())
            .collect();
        // Ранний клип стоит первым.
        assert_eq!(
            starts,
            vec![
                Time::ZERO.ticks(),
                Time::try_from_secs_f64(10.0).unwrap().ticks(),
            ]
        );
    }

    // Проверяем, что два маркера в одном кадре проекта отклоняются.
    #[test]
    // Тест маркеров одного кадра.
    fn markers_in_one_frame_are_rejected() {
        // Два маркера стоят неразличимо близко.
        let mut parts = minimal_restore();
        // Маркеры идут с разницей в один тик при 30 кадрах в секунду.
        parts.markers = vec![
            // Первый маркер в нуле.
            MarkerRestore {
                id: MarkerId::from_value(10),
                at: Time::ZERO,
            },
            // Второй маркер на тик позже: это тот же кадр.
            MarkerRestore {
                id: MarkerId::from_value(11),
                at: Time::from_ticks(1),
            },
        ];
        // Сборка обязана отказать.
        assert_eq!(
            Project::restore(parts),
            Err(RestoreError::MarkerRejected(
                MarkerOpError::DuplicateInFrame
            ))
        );
    }

    // Проверяем, что маркеры восстанавливаются в порядке времени.
    #[test]
    // Тест порядка маркеров.
    fn markers_keep_time_order() {
        // В файле маркеры идут в обратном порядке.
        let mut parts = minimal_restore();
        // Поздний маркер записан первым.
        parts.markers = vec![
            // Маркер на пятой секунде.
            MarkerRestore {
                id: MarkerId::from_value(10),
                at: Time::try_from_secs_f64(5.0).unwrap(),
            },
            // Маркер на второй секунде.
            MarkerRestore {
                id: MarkerId::from_value(11),
                at: Time::try_from_secs_f64(2.0).unwrap(),
            },
        ];
        // Собираем документ.
        let project = Project::restore(parts).expect("описание должно собраться");
        // Линейка держит порядок по времени.
        let times: Vec<i64> = project.markers().iter().map(|m| m.at().ticks()).collect();
        // Первым идёт ранний маркер.
        assert_eq!(
            times,
            vec![
                Time::try_from_secs_f64(2.0).unwrap().ticks(),
                Time::try_from_secs_f64(5.0).unwrap().ticks(),
            ]
        );
    }

    // Проверяем, что состояние дорожки переносится из файла.
    #[test]
    // Тест состояния дорожки.
    fn track_state_survives_reading() {
        // Дорожка записана скрытой, заблокированной и приглушённой.
        let mut parts = minimal_restore();
        // Ставим все три признака.
        parts.tracks[0].visible = false;
        parts.tracks[0].locked = true;
        parts.tracks[0].muted = true;
        // Собираем документ.
        let project = Project::restore(parts).expect("описание должно собраться");
        // Признаки дошли до документа.
        assert!(!project.tracks()[0].visible());
        assert!(project.tracks()[0].locked());
        assert!(project.tracks()[0].muted());
    }

    // Проверяем, что после чтения новые объекты получают свободные номера.
    #[test]
    // Тест продолжения нумерации.
    fn allocator_continues_after_loaded_ids() {
        // В описании заняты номера 1, 2 и 3.
        let parts = minimal_restore();
        // Собираем документ.
        let mut project = Project::restore(parts).expect("описание должно собраться");
        // Добавляем дорожку: её номер обязан быть свободным.
        let new_track = project.add_track(TrackKind::Audio, "A1");
        // Новый номер больше всех, что были в файле.
        assert!(new_track.value() > 3);
        // Новый источник тоже получает свободный номер.
        let new_source = project
            .add_media_source(
                "music.wav",
                MediaKind::Audio,
                Time::try_from_secs_f64(3.0).unwrap(),
            )
            .expect("источник должен добавиться");
        // Номер не повторяет занятые значения.
        assert!(new_source.value() > new_track.value());
    }

    // Проверяем, что скорость и стиль клипа переносятся без изменений.
    #[test]
    // Тест свойств клипа.
    fn clip_speed_and_style_survive_reading() {
        // Клип записан со скоростью два и своим стилем.
        let mut parts = minimal_restore();
        // Ставим скорость два.
        parts.tracks[0].clips[0].speed = Speed::from_multiplier(2.0).unwrap();
        // Ставим заметный стиль.
        parts.tracks[0].clips[0].style.opacity = 42.0;
        // Собираем документ.
        let project = Project::restore(parts).expect("описание должно собраться");
        // Находим клип в документе.
        let clip = project
            .clip(ClipId::from_value(3))
            .expect("клип должен быть");
        // Скорость сохранилась как точная дробь.
        assert_eq!(clip.speed().ratio(), Rational::whole(2));
        // Свойство стиля сохранилось.
        assert_eq!(clip.style().opacity, 42.0);
    }
}
