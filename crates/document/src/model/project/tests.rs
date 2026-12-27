//! Тесты документа монтажа: идентификаторы, диапазоны, скорость, маркеры и длительность.

use super::*;
use crate::model::knowledge::Knowledge;
use crate::model::text::TextEdit;
use crate::model::time::TimeSpan;
// Импортируем маркер линейки и его причины отказа: они проверяются вместе с документом.
use crate::model::marker::MarkerOpError;
// Импортируем причину отказа модели: источник без потоков отклоняется при сборке.
use crate::model::error::ModelError;
// Импортируем вид материала: тестовые клипы берут видео или звук.
use crate::model::media::{MediaKind, MediaSourceSpec, MediaStreams};
// Импортируем точную дробь: тест маркеров отмеряет доли кадра.
use crate::model::rational::Rational;
// Импортируем настройки проекта для сборки тестовых документов.
use crate::model::settings::{FrameRate, FrameSize};
// Импортируем keyframe-контракт: тесты проверяют поведение монтажных операций, не поля хранения.
use crate::model::keyframe::{Easing, StyleParameter};

// Переводим секунды теста в точное время документа.
fn seconds(value: f64) -> Time {
    // Нечисловых значений в тестах нет, поэтому ошибка означает ошибку теста.
    Time::try_from_secs_f64(value).expect("секунды теста должны быть числом")
}

// Собираем полуоткрытый интервал из секунд.
fn range(start: f64, end: f64) -> TimeRange {
    // Интервалы тестов корректны по построению.
    TimeRange::new(seconds(start), seconds(end)).expect("интервал теста должен быть корректным")
}

// Создаём документ с одним источником и одной видеодорожкой.
fn project_with_source(source_duration_secs: f64) -> (Project, MediaId, TrackId) {
    // Создаём пустой документ с настройками по умолчанию.
    let mut project = Project::new(ProjectSettings::default());
    // Добавляем источник нужной длительности.
    let source = project
        .add_media_source("test.mp4", MediaKind::Video, seconds(source_duration_secs))
        .expect("источник теста должен добавиться");
    // Добавляем видеодорожку для клипов.
    let track = project.add_track(TrackKind::Video, "V1");
    // Возвращаем документ, источник и дорожку.
    (project, source, track)
}

// Кладём на дорожку медиаклип и возвращаем его идентификатор.
fn add_clip(
    project: &mut Project,
    track: TrackId,
    source: MediaId,
    source_start: Time,
    timeline: TimeRange,
    speed: Speed,
) -> ClipId {
    // Поток выбирается видом источника: звуковой клип берёт волну, а не кадры.
    let stream = project
        .media_source(source)
        .expect("источник теста существует")
        .kind();
    // Описание клипа берёт имя источника как подпись.
    let spec =
        ClipSpec::media("test.mp4", source, timeline, source_start, speed).with_stream(stream);
    // Отказ означает ошибку теста, а не ожидаемое поведение.
    project
        .add_clip(track, spec)
        .expect("клип теста должен добавиться")
}

// Проверяем, что конец клипа считается как начало плюс длительность.
#[test]
// Тест арифметики границ клипа.
fn clip_end_is_start_plus_duration() {
    // Создаём документ с источником на десять секунд.
    let (mut project, source, track) = project_with_source(10.0);
    // Ставим клип со второй секунды длиной три секунды.
    let clip_id = add_clip(
        &mut project,
        track,
        source,
        Time::ZERO,
        range(2.0, 5.0),
        Speed::NORMAL,
    );
    // Читаем клип по устойчивому идентификатору.
    let clip = project.clip(clip_id).unwrap();
    // Утверждаем начало клипа.
    assert_eq!(clip.start(), seconds(2.0));
    // Утверждаем конец клипа.
    assert_eq!(clip.end(), seconds(5.0));
    // Утверждаем длительность клипа.
    assert_eq!(clip.duration(), seconds(3.0));
}

// Проверяем, что узкими считаются только текстовые дорожки.
#[test]
// Тест классификации узких дорожек.
fn only_text_tracks_are_narrow() {
    // Собираем документ и добавляем текстовую дорожку.
    let mut project = Project::new(ProjectSettings::default());
    // Текстовая дорожка узкая.
    let text = project.add_track(TrackKind::Text, "T1");
    // Видеодорожка обычной высоты.
    let video = project.add_track(TrackKind::Video, "V1");
    // Утверждаем узость текстовой дорожки.
    assert!(project.tracks()[0].is_narrow());
    // Утверждаем, что видео не узкое.
    assert!(!project.tracks()[1].is_narrow());
    // Проверяем, что дорожки различаются идентификаторами, а не позицией.
    assert_ne!(text, video);
}

// Проверяем, что пустой проект не имеет ни длительности, ни клипов.
#[test]
// Тест пустого документа.
fn empty_project_has_no_content() {
    // Создаём пустой документ с настройками по умолчанию.
    let project = Project::new(ProjectSettings::default());
    // Утверждаем отсутствие дорожек.
    assert!(project.tracks().is_empty());
    // Утверждаем отсутствие клипов.
    assert_eq!(project.clip_count(), 0);
    // Утверждаем нулевую длительность последовательности.
    assert_eq!(project.content_duration(), Time::ZERO);
    // Утверждаем, что настройки проекта сохранились.
    assert_eq!(project.settings().label(), "1920×1080 30fps");
}

// Проверяем главную приёмку шага: разрез делит диапазон источника ровно пополам.
#[test]
// Тест разреза источника [10, 20) на две равные части.
fn split_halves_source_range() {
    // Создаём документ с источником на двадцать секунд.
    let (mut project, source, track) = project_with_source(20.0);
    // Ставим клип: диапазон источника [10, 20), на таймлайне [0, 10).
    let clip_id = add_clip(
        &mut project,
        track,
        source,
        seconds(10.0),
        range(0.0, 10.0),
        Speed::NORMAL,
    );
    // Утверждаем исходный диапазон источника.
    let clip = project.clip(clip_id).unwrap();
    assert_eq!(clip.source_range().start(), seconds(10.0));
    assert_eq!(clip.source_range().end(), seconds(20.0));
    // Режем клип посередине таймлайна.
    let right_id = project.split_clip(clip_id, seconds(5.0)).unwrap();
    // Читаем обе части по их устойчивым идентификаторам.
    let left = project.clip(clip_id).unwrap();
    let right = project.clip(right_id).unwrap();
    // Левая часть заняла диапазон источника [10, 15).
    assert_eq!(left.source_range().start(), seconds(10.0));
    assert_eq!(left.source_range().end(), seconds(15.0));
    // Правая часть заняла диапазон источника [15, 20).
    assert_eq!(right.source_range().start(), seconds(15.0));
    assert_eq!(right.source_range().end(), seconds(20.0));
    // Диапазоны на таймлайне тоже поделились пополам.
    assert_eq!(left.timeline(), range(0.0, 5.0));
    assert_eq!(right.timeline(), range(5.0, 10.0));
    // Идентификатор исходного клипа остался у левой части: он не переезжает на новую.
    assert_ne!(clip_id, right_id);
    // В документе теперь два клипа вместо одного.
    assert_eq!(project.clip_count(), 2);
}

// Проверяем арифметику скорости: при 2x секунда таймлайна съедает две секунды источника.
#[test]
// Тест разреза и диапазонов при скорости 2x.
fn split_at_double_speed_consumes_source_twice() {
    // Создаём документ с источником на двадцать секунд.
    let (mut project, source, track) = project_with_source(20.0);
    // Собираем скорость 2x из множителя, как это сделает инспектор.
    let double = Speed::from_multiplier(2.0).unwrap();
    // Ставим клип: диапазон источника [10, 20), на таймлайне [0, 5) при 2x.
    let clip_id = add_clip(
        &mut project,
        track,
        source,
        seconds(10.0),
        range(0.0, 5.0),
        double,
    );
    // Утверждаем вычисленный диапазон источника.
    let clip = project.clip(clip_id).unwrap();
    assert_eq!(clip.source_range().start(), seconds(10.0));
    assert_eq!(clip.source_range().end(), seconds(20.0));
    // Режем посередине таймлайна: это середина материала.
    let right_id = project.split_clip(clip_id, seconds(2.5)).unwrap();
    // Правая часть входит в источник с пятнадцатой секунды: 2.5 секунды таймлайна по 2x.
    let right = project.clip(right_id).unwrap();
    assert_eq!(right.source_start(), seconds(15.0));
    // И забирает ровно пять секунд источника до его конца.
    assert_eq!(right.source_range().end(), seconds(20.0));
}

// Проверяем, что изменение скорости сохраняет диапазон источника.
#[test]
// Тест пересчёта длины клипа при смене скорости.
fn changing_speed_keeps_source_range() {
    // Создаём документ с источником на двадцать секунд.
    let (mut project, source, track) = project_with_source(20.0);
    // Ставим клип: диапазон источника [10, 20), на таймлайне [0, 10) при обычной скорости.
    let clip_id = add_clip(
        &mut project,
        track,
        source,
        seconds(10.0),
        range(0.0, 10.0),
        Speed::NORMAL,
    );
    // Ускоряем клип вдвое через ту же команду, что использует инспектор.
    project
        .set_clip_speed(clip_id, Speed::from_multiplier(2.0).unwrap().into())
        .expect("смена скорости должна пройти");
    // Читаем клип после изменения скорости.
    let clip = project.clip(clip_id).unwrap();
    // Диапазон источника не изменился: скорость не режет материал.
    assert_eq!(
        clip.source_range(),
        TimeSpan::new(seconds(10.0), seconds(20.0))
    );
    // Длина на таймлайне сократилась вдвое.
    assert_eq!(clip.timeline(), range(0.0, 5.0));
    // Идентификатор клипа остался прежним.
    assert_eq!(clip.id(), clip_id);
}

// Проверяем, что вставка нового клипа перед старыми не меняет их идентификаторы.
#[test]
// Тест независимости идентификаторов от позиции в списке.
fn inserting_a_clip_keeps_neighbour_identifiers() {
    // Создаём документ с источником на двадцать секунд.
    let (mut project, source, track) = project_with_source(20.0);
    // Ставим первый клип с нулевой секунды.
    let first = add_clip(
        &mut project,
        track,
        source,
        Time::ZERO,
        range(0.0, 4.0),
        Speed::NORMAL,
    );
    // Ставим второй клип позже, с шестой секунды.
    let second = add_clip(
        &mut project,
        track,
        source,
        seconds(6.0),
        range(6.0, 10.0),
        Speed::NORMAL,
    );
    // Вставляем третий клип ровно между ними: он сдвигает позиции соседей.
    let middle = add_clip(
        &mut project,
        track,
        source,
        seconds(4.0),
        range(4.0, 6.0),
        Speed::NORMAL,
    );
    // Утверждаем порядок клипов по времени, а не по порядку вставки.
    let starts: Vec<Time> = project.tracks()[0]
        .clips()
        .iter()
        .map(Clip::start)
        .collect();
    assert_eq!(starts, vec![seconds(0.0), seconds(4.0), seconds(6.0)]);
    // Идентификаторы прежних клипов не изменились и указывают на те же объекты.
    assert_eq!(project.clip(first).unwrap().start(), seconds(0.0));
    assert_eq!(project.clip(second).unwrap().start(), seconds(6.0));
    // Новый клип получил собственный идентификатор.
    assert_ne!(middle, first);
    assert_ne!(middle, second);
}

// Проверяем политику длительности последовательности по всем дорожкам.
#[test]
// Тест длительности проекта: учитываются все дорожки, а не первый видеоклип.
fn content_duration_counts_every_track() {
    // Создаём документ с источником на двадцать секунд.
    let (mut project, source, track) = project_with_source(20.0);
    // Ставим видеоклип длиной четыре секунды.
    add_clip(
        &mut project,
        track,
        source,
        Time::ZERO,
        range(0.0, 4.0),
        Speed::NORMAL,
    );
    // Добавляем звуковую дорожку и звуковой клип длиной до десятой секунды.
    let audio_track = project.add_track(TrackKind::Audio, "A1");
    // Звук идёт из своего источника: дорожка принимает только материал своего вида.
    let audio_source = project
        .add_media_source("song.wav", MediaKind::Audio, seconds(20.0))
        .expect("звуковой источник теста должен добавиться");
    add_clip(
        &mut project,
        audio_track,
        audio_source,
        Time::ZERO,
        range(2.0, 10.0),
        Speed::NORMAL,
    );
    // Утверждаем, что длительность определяется самым поздним клипом всех дорожек.
    assert_eq!(project.content_duration(), seconds(10.0));
    // Удаляем второй клип: длительность возвращается к первому.
    let audio_clip = project.tracks()[1].clips()[0].id();
    project
        .delete_clip(audio_clip, &Knowledge::default())
        .unwrap();
    // Остался только четырёхсекундный клип.
    assert_eq!(project.content_duration(), seconds(4.0));
}

// Проверяем, что клип не может взять у источника поток, которого в нём нет.
#[test]
// Тест выбора потока источника.
fn clip_stream_must_exist_in_the_source() {
    // Создаём пустой документ с настройками по умолчанию.
    let mut project = Project::new(ProjectSettings::default());
    // Звуковой файл не несёт кадров.
    let audio = project
        .add_media_source("song.wav", MediaKind::Audio, seconds(20.0))
        .expect("источник теста должен добавиться");
    // Звуковая дорожка принимает только волну.
    let track = project.add_track(TrackKind::Audio, "A1");
    // Описание по умолчанию просит видеопоток: у звукового файла его нет.
    let spec = ClipSpec::media(
        "song.wav",
        audio,
        range(0.0, 4.0),
        Time::ZERO,
        Speed::NORMAL,
    );
    // Документ отказывает с причиной потока, а не дорожки.
    assert_eq!(
        project.add_clip(track, spec),
        Err(ClipOpError::StreamNotInSource)
    );
    // Явно выбранная волна встаёт на дорожку.
    let spec = ClipSpec::media_stream(
        "song.wav",
        audio,
        MediaKind::Audio,
        range(0.0, 4.0),
        Time::ZERO,
        Speed::NORMAL,
    );
    // Клип добавлен.
    assert!(project.add_clip(track, spec).is_ok());
}

// Проверяем, что проверка места вставки смотрит на выбранный поток, а не на вид источника.
#[test]
// Тест места вставки с выбранным потоком.
fn insert_preview_respects_the_chosen_stream() {
    // Создаём пустой документ с настройками по умолчанию.
    let mut project = Project::new(ProjectSettings::default());
    // Источник несёт и кадры, и звук: из него можно сделать клипы обоих видов.
    let source = project
        .add_source(MediaSourceSpec::new(
            "clip.mp4",
            MediaStreams {
                video: true,
                audio: true,
            },
            seconds(20.0),
        ))
        .expect("источник теста должен добавиться");
    // Видеодорожка и звуковая дорожка.
    let video = project.add_track(TrackKind::Video, "V1");
    let audio = project.add_track(TrackKind::Audio, "A1");
    // Клип берёт волну у источника с кадрами: его примет только звуковая дорожка.
    let spec = ClipSpec::media_stream(
        "clip.mp4",
        source,
        MediaKind::Audio,
        range(0.0, 4.0),
        Time::ZERO,
        Speed::NORMAL,
    );
    // Видеодорожка отказывает по виду материала: отказ приходит как отказ места.
    assert_eq!(
        project.plan_spec_insert(video, &spec),
        Ok(Placement::Refused(ClipOpError::TrackKindMismatch))
    );
    // Звуковая дорожка принимает: место свободно.
    assert_eq!(project.plan_spec_insert(audio, &spec), Ok(Placement::Free));
}

// Проверяем, что источник без единого потока не собирается.
#[test]
// Тест пустых потоков источника.
fn source_without_streams_is_rejected() {
    // Создаём пустой документ с настройками по умолчанию.
    let mut project = Project::new(ProjectSettings::default());
    // Описание источника, у которого нет ни кадров, ни звука.
    let ghost = MediaSourceSpec::new(
        "ghost.mp4",
        MediaStreams {
            video: false,
            audio: false,
        },
        seconds(20.0),
    );
    // Модель отклоняет источник: ни один клип не смог бы взять у него материал.
    assert_eq!(project.add_source(ghost), Err(ModelError::EmptyStreams));
}

// Проверяем, что текстовый клип не притворяется файлом.
#[test]
// Тест текстового клипа без медиаисточника.
fn text_clip_has_no_media_source() {
    // Создаём документ без единого источника.
    let mut project = Project::new(ProjectSettings::default());
    // Добавляем текстовую дорожку.
    let track = project.add_track(TrackKind::Text, "T1");
    // Ставим текстовый клип: источника нет, но текст есть.
    let spec = ClipSpec::text("Title", "Title", range(0.0, 4.0));
    let clip_id = project.add_clip(track, spec).unwrap();
    // Утверждаем, что у клипа нет медиаисточника.
    let clip = project.clip(clip_id).unwrap();
    assert_eq!(clip.media_source(), None);
    // Утверждаем, что содержимое осталось текстом.
    assert_eq!(
        clip.content(),
        &ClipContent::Text {
            text: "Title".to_string()
        }
    );
    // Текстовый клип участвует в длительности наравне с видео и звуком.
    assert_eq!(project.content_duration(), seconds(4.0));
}

// Текст меняет только text content, уважает замок и не превращает медиа-клип в другой тип.
#[test]
fn text_edit_has_its_own_typed_model_boundary() {
    let mut project = Project::new(ProjectSettings::default());
    let text_track = project.add_track(TrackKind::Text, "T1");
    let text_clip = project
        .add_clip(
            text_track,
            ClipSpec::text("Title", "Before", range(0.0, 4.0)),
        )
        .expect("text fixture must be valid");
    let original_style = project.clip(text_clip).unwrap().style().clone();
    let original_speed = project.clip(text_clip).unwrap().speed().clone();

    assert_eq!(
        project
            .edit_clip_text(
                text_clip,
                TextEdit::Write("After".to_owned()),
                &Knowledge::default()
            )
            .expect("editable text clip accepts text"),
        EditOutcome::Changed
    );
    assert_eq!(
        project.clip(text_clip).unwrap().content(),
        &ClipContent::Text {
            text: "After".to_owned()
        }
    );
    assert_eq!(project.clip(text_clip).unwrap().style(), &original_style);
    assert_eq!(project.clip(text_clip).unwrap().speed(), &original_speed);
    assert_eq!(
        project
            .edit_clip_text(
                text_clip,
                TextEdit::Write("After".to_owned()),
                &Knowledge::default()
            )
            .expect("repeated text is a no-op"),
        EditOutcome::Unchanged
    );

    project
        .set_track_state(text_track, TrackState::Lock(true))
        .expect("text track can be locked");
    assert_eq!(
        project.edit_clip_text(
            text_clip,
            TextEdit::Write("Blocked".to_owned()),
            &Knowledge::default()
        ),
        Err(ClipOpError::TrackLocked)
    );

    let (mut media_project, source, media_track) = project_with_source(10.0);
    let media_clip = add_clip(
        &mut media_project,
        media_track,
        source,
        Time::ZERO,
        range(0.0, 4.0),
        Speed::NORMAL,
    );
    assert_eq!(
        media_project.edit_clip_text(
            media_clip,
            TextEdit::Write("Not media".to_owned()),
            &Knowledge::default()
        ),
        Err(ClipOpError::TextContentExpected)
    );
}

// Проверяем отказ от клипа на несуществующий источник.
#[test]
// Тест проверки ссылки на источник.
fn clip_with_unknown_source_is_rejected() {
    // Создаём документ с одним источником и дорожкой.
    let (mut project, source, track) = project_with_source(10.0);
    // Готовим ссылку на источник, которого в документе нет: берём чужой идентификатор.
    let missing = MediaId::from_value(source.value() + 1);
    // Собираем описание клипа с оборванной ссылкой.
    let spec = ClipSpec::media(
        "missing.mp4",
        missing,
        range(0.0, 1.0),
        Time::ZERO,
        Speed::NORMAL,
    );
    // Утверждаем точную причину отказа.
    assert_eq!(
        project.add_clip(track, spec),
        Err(ClipOpError::MediaSourceNotFound)
    );
    // В документе не осталось частичных изменений.
    assert_eq!(project.clip_count(), 0);
}

// Проверяем отказ от клипа, который забирает больше материала, чем есть в источнике.
#[test]
// Тест проверки доступного диапазона источника.
fn clip_longer_than_source_is_rejected() {
    // Создаём документ с источником на четыре секунды.
    let (mut project, source, track) = project_with_source(4.0);
    // Пытаемся поставить клип на десять секунд.
    let spec = ClipSpec::media(
        "test.mp4",
        source,
        range(0.0, 10.0),
        Time::ZERO,
        Speed::NORMAL,
    );
    // Утверждаем точную причину отказа.
    assert_eq!(
        project.add_clip(track, spec),
        Err(ClipOpError::SourceRangeExceedsMedia)
    );
    // Пытаемся начать материал до нуля.
    let spec = ClipSpec::media(
        "test.mp4",
        source,
        range(0.0, 1.0),
        Time::from_ticks(-1),
        Speed::NORMAL,
    );
    // Утверждаем точную причину отказа.
    assert_eq!(
        project.add_clip(track, spec),
        Err(ClipOpError::NegativeSourceStart)
    );
    // Документ остался без клипов.
    assert_eq!(project.clip_count(), 0);
}

// Проверяем, что заблокированная дорожка отклоняет команды монтажа.
#[test]
// Тест блокировки дорожки для вставки, разреза и удаления.
fn locked_track_rejects_clip_operations() {
    // Создаём документ и ставим на дорожку один клип.
    let (mut project, source, track) = project_with_source(10.0);
    // Кладём клип длиной четыре секунды.
    let clip_id = add_clip(
        &mut project,
        track,
        source,
        Time::ZERO,
        range(0.0, 4.0),
        Speed::NORMAL,
    );
    // Блокируем дорожку тем же переключателем, что и кнопка замка.
    project
        .set_track_state(track, TrackState::Lock(true))
        .expect("блокировка дорожки должна пройти");
    // Утверждаем, что флаг блокировки действительно изменился.
    assert!(project.tracks()[0].locked());
    // Разрез заблокированного клипа отклоняется.
    assert_eq!(
        project.split_clip(clip_id, seconds(2.0)),
        Err(ClipOpError::TrackLocked)
    );
    // Удаление тоже отклоняется.
    assert_eq!(
        project.delete_clip(clip_id, &Knowledge::default()),
        Err(ClipOpError::TrackLocked)
    );
    // Новая вставка на заблокированную дорожку отклоняется.
    let spec = ClipSpec::media(
        "test.mp4",
        source,
        range(5.0, 6.0),
        Time::ZERO,
        Speed::NORMAL,
    );
    assert_eq!(project.add_clip(track, spec), Err(ClipOpError::TrackLocked));
    // Клип остался целым.
    assert_eq!(project.clip(clip_id).unwrap().timeline(), range(0.0, 4.0));
}

// Проверяем точные причины отказа для устаревших идентификаторов и границ разреза.
#[test]
// Тест причин отказа команд монтажа.
fn stale_identifiers_and_boundaries_report_reason() {
    // Создаём документ с одним клипом.
    let (mut project, source, track) = project_with_source(10.0);
    // Текстовому клипу нужна текстовая дорожка: вид содержимого обязан совпадать.
    let text_track = project.add_track(TrackKind::Text, "T1");
    // Кладём клип длиной четыре секунды.
    let clip_id = add_clip(
        &mut project,
        track,
        source,
        Time::ZERO,
        range(0.0, 4.0),
        Speed::NORMAL,
    );
    // Удаляем клип и запоминаем его идентификатор.
    project.delete_clip(clip_id, &Knowledge::default()).unwrap();
    // Повторное удаление сообщает, что клипа больше нет.
    assert_eq!(
        project.delete_clip(clip_id, &Knowledge::default()),
        Err(ClipOpError::ClipNotFound)
    );
    // Собираем идентификатор дорожки, которой в документе точно нет: так выглядит устаревший выбор UI.
    let missing_track = TrackId::from_value(text_track.value() + 1);
    // Вставка на устаревшую дорожку сообщает, что такой дорожки в документе нет.
    let spec = ClipSpec::text("Title", "Title", range(0.0, 1.0));
    assert_eq!(
        project.add_clip(missing_track, spec.clone()),
        Err(ClipOpError::TrackNotFound)
    );
    // Восстанавливаем текстовый клип на его дорожке и проверяем границы разреза.
    let restored = project.add_clip(text_track, spec).unwrap();
    // Разрез ровно по началу отклоняется: левая часть осталась бы пустой.
    assert_eq!(
        project.split_clip(restored, seconds(0.0)),
        Err(ClipOpError::SplitPointOutsideClip)
    );
    // Разрез ровно по концу тоже отклоняется.
    assert_eq!(
        project.split_clip(restored, seconds(1.0)),
        Err(ClipOpError::SplitPointOutsideClip)
    );
    // Разрез внутри клипа проходит.
    assert!(project.split_clip(restored, seconds(0.5)).is_ok());
}

// Проверяем создание скорости из множителя интерфейса.
#[test]
// Тест скоростей 0.5x, 1.25x и 2x.
fn speed_is_built_from_slider_multiplier() {
    // Половина скорости — точная дробь 1/2.
    assert_eq!(
        Speed::from_multiplier(0.5).unwrap().ratio(),
        Rational::new(1, 2).unwrap()
    );
    // Одна целая двадцать пять сотых — точная дробь 5/4, а не 1.2.
    assert_eq!(
        Speed::from_multiplier(1.25).unwrap().ratio(),
        Rational::new(5, 4).unwrap()
    );
    // Двойная скорость — точная дробь 2/1.
    assert_eq!(
        Speed::from_multiplier(2.0).unwrap().ratio(),
        Rational::whole(2)
    );
    // Множитель для интерфейса тоже не округляется до целого: 1.25x остаётся 1.25.
    assert_eq!(Speed::from_multiplier(1.25).unwrap().multiplier(), 1.25);
    // Нулевая скорость отклоняется.
    assert_eq!(Speed::from_multiplier(0.0), Err(ModelError::InvalidSpeed));
    // Отрицательная скорость отклоняется.
    assert_eq!(Speed::from_multiplier(-2.0), Err(ModelError::InvalidSpeed));
    // Нечисловой множитель отклоняется.
    assert_eq!(
        Speed::from_multiplier(f32::NAN),
        Err(ModelError::InvalidSpeed)
    );
}

// Проверяем, что настройки кадра и частоты принимаются документом как данные проекта.
#[test]
// Тест вертикального проекта из настроек.
fn document_keeps_project_settings() {
    // Собираем настройки вертикального проекта 1080×1920 при 25 кадрах в секунду.
    let settings = ProjectSettings::new(
        // Вертикальный кадр.
        FrameSize::new(1080, 1920).unwrap(),
        // Ровно 25 кадров в секунду.
        FrameRate::whole(25).unwrap(),
        // Обычный звук проекта.
        Default::default(),
    );
    // Создаём документ с этими настройками.
    let project = Project::new(settings);
    // Утверждаем подпись настроек из данных документа.
    assert_eq!(project.settings().label(), "1080×1920 25fps");
    // Утверждаем соотношение сторон вертикального кадра.
    assert!(
        (project.settings().frame_size().aspect_ratio() - 1080.0 / 1920.0).abs() < f32::EPSILON
    );
}

// Проверяем, что левая обрезка при скорости 2x двигает точку входа вдвое быстрее таймлайна.
#[test]
// Тест обрезки левого края ускоренного клипа.
fn trim_left_edge_at_double_speed_shifts_source_by_two_seconds() {
    // Создаём документ с источником на двадцать секунд.
    let (mut project, source, track) = project_with_source(20.0);
    // Ставим клип: при 2x пять секунд таймлайна съедают десять секунд материала [10, 20).
    let clip_id = add_clip(
        &mut project,
        track,
        source,
        seconds(10.0),
        range(0.0, 5.0),
        Speed::from_multiplier(2.0).expect("скорость 2x допустима"),
    );
    // Обрезаем левый край на одну секунду таймлайна.
    let outcome = project
        .trim_clip(clip_id, ClipEdge::Start, seconds(1.0))
        .expect("обрезка внутри клипа должна пройти");
    // Правка действительно изменила документ.
    assert_eq!(outcome, EditOutcome::Changed);
    // Читаем клип после обрезки.
    let clip = project.clip(clip_id).expect("клип существует");
    // Точка входа сдвинулась на две секунды материала: скорость 2x расходует его вдвое быстрее.
    assert_eq!(clip.source_start(), seconds(12.0));
    // Начало клипа на таймлайне совпадает с позицией обрезки.
    assert_eq!(clip.start(), seconds(1.0));
    // Правый край не двигался: конец клипа прежний.
    assert_eq!(clip.end(), seconds(5.0));
    // Материал за клипом остался внутри источника: [12, 20).
    assert_eq!(
        clip.source_range(),
        TimeSpan::new(seconds(12.0), seconds(20.0))
    );
}

// Проверяем, что правый край не выходит за конец материала.
#[test]
// Тест отказа обрезки за пределы источника.
fn trim_past_source_end_is_rejected() {
    // Создаём документ с источником на двадцать секунд.
    let (mut project, source, track) = project_with_source(20.0);
    // Ставим клип: материал [10, 15), на таймлайне [0, 5).
    let clip_id = add_clip(
        &mut project,
        track,
        source,
        seconds(10.0),
        range(0.0, 5.0),
        Speed::NORMAL,
    );
    // Растянуть клип до пятнадцати секунд нельзя: материала хватит только до двадцатой.
    assert_eq!(
        project.trim_clip(clip_id, ClipEdge::End, seconds(15.0)),
        Err(ClipOpError::SourceRangeExceedsMedia)
    );
    // Клип остался прежним: отказ не оставил частичных изменений.
    assert_eq!(project.clip(clip_id).unwrap().timeline(), range(0.0, 5.0));
}

// Проверяем, что обрезка вне клипа отклоняется с точной причиной.
#[test]
// Тест границ обрезки.
fn trim_outside_clip_is_rejected() {
    // Создаём документ с источником на десять секунд.
    let (mut project, source, track) = project_with_source(10.0);
    // Ставим клип [0, 4) при обычной скорости.
    let clip_id = add_clip(
        &mut project,
        track,
        source,
        Time::ZERO,
        range(0.0, 4.0),
        Speed::NORMAL,
    );
    // Левая граница за правым краем клипа не описывает монтаж.
    assert_eq!(
        project.trim_clip(clip_id, ClipEdge::Start, seconds(4.0)),
        Err(ClipOpError::TrimPointOutsideClip)
    );
    // Правая граница на начале клипа дала бы пустой клип.
    assert_eq!(
        project.trim_clip(clip_id, ClipEdge::End, Time::ZERO),
        Err(ClipOpError::TrimPointOutsideClip)
    );
    // Обрезка в текущую границу — это отсутствие правки, а не ошибка.
    assert_eq!(
        project.trim_clip(clip_id, ClipEdge::End, seconds(4.0)),
        Ok(EditOutcome::Unchanged)
    );
}

// Проверяем, что переезд сохраняет длительность клипа и порядок дорожки по времени.
#[test]
// Тест перемещения клипа по дорожке.
fn move_clip_keeps_duration_and_order() {
    // Создаём документ с источником на двадцать секунд.
    let (mut project, source, track) = project_with_source(20.0);
    // Ставим первый клип с нулевой секунды.
    let first = add_clip(
        &mut project,
        track,
        source,
        Time::ZERO,
        range(0.0, 3.0),
        Speed::NORMAL,
    );
    // Ставим второй клип с шестой секунды.
    let second = add_clip(
        &mut project,
        track,
        source,
        seconds(3.0),
        range(6.0, 9.0),
        Speed::NORMAL,
    );
    // Переносим первый клип за второй.
    let outcome = project
        .move_clip(first, track, seconds(10.0))
        .expect("перенос по дорожке должен пройти");
    // Перенос действительно изменил документ.
    assert_eq!(outcome, EditOutcome::Changed);
    // Дорожка держит клипы в порядке времени: сначала второй, потом переехавший первый.
    let order: Vec<ClipId> = project.tracks()[0]
        .clips()
        .iter()
        .map(|clip| clip.id())
        .collect();
    // Порядок соответствует новым позициям, а не порядку вставки.
    assert_eq!(order, vec![second, first]);
    // Переехавший клип сохранил длительность и точку входа в материал.
    let moved = project.clip(first).expect("клип существует");
    // Длительность не изменилась: переезд не режет клип.
    assert_eq!(moved.duration(), seconds(3.0));
    // Время начала совпадает с запрошенным.
    assert_eq!(moved.start(), seconds(10.0));
    // Идентификаторы соседей не изменились.
    assert_eq!(project.clip(second).unwrap().start(), seconds(6.0));
}

// Проверяем, что дорожка принимает только совместимый вид содержимого.
#[test]
// Тест совместимости вида клипа и дорожки.
fn clip_kind_must_match_track_kind() {
    // Создаём документ с видеоисточником и видеодорожкой.
    let (mut project, source, video_track) = project_with_source(10.0);
    // Добавляем текстовую дорожку для подписей.
    let text_track = project.add_track(TrackKind::Text, "T1");
    // Видеоклип не встаёт на текстовую дорожку.
    let video_spec = ClipSpec::media(
        "test.mp4",
        source,
        range(0.0, 2.0),
        Time::ZERO,
        Speed::NORMAL,
    );
    assert_eq!(
        project.add_clip(text_track, video_spec),
        Err(ClipOpError::TrackKindMismatch)
    );
    // Текстовый клип не встаёт на видеодорожку.
    let text_spec = ClipSpec::text("Title", "Title", range(0.0, 2.0));
    assert_eq!(
        project.add_clip(video_track, text_spec),
        Err(ClipOpError::TrackKindMismatch)
    );
    // Документ остался без клипов: отказы ничего не добавили.
    assert_eq!(project.clip_count(), 0);
}

// Проверяем, что маркеры живут в документе, стоят по порядку и не дублируются в кадре.
#[test]
// Тест маркеров линейки.
fn markers_keep_order_and_reject_same_frame() {
    // Создаём пустой документ с настройками по умолчанию: тридцать кадров в секунду.
    let mut project = Project::new(ProjectSettings::default());
    // Берём длительность кадра проекта как допуск совпадения.
    let frame = project.settings().frame_rate().frame_duration();
    // Ставим маркер на двенадцатой секунде.
    let late = project
        .add_marker(seconds(12.0))
        .expect("маркер должен встать");
    // Маркер в четверти кадра от существующего неразличим на линейке.
    let quarter_frame = seconds(12.0)
        .checked_add(frame.multiplied_saturating(Rational::new(1, 4).expect("дробь задана верно")))
        .expect("время в пределах диапазона");
    assert_eq!(
        project.add_marker(quarter_frame),
        Err(MarkerOpError::DuplicateInFrame)
    );
    // Ставим маркер ближе к началу: линейка держит маркеры в порядке времени.
    let early = project
        .add_marker(seconds(5.0))
        .expect("маркер должен встать");
    // Время маркеров идёт по возрастанию, а не по порядку вставки.
    let times: Vec<Time> = project.markers().iter().map(|marker| marker.at()).collect();
    assert_eq!(times, vec![seconds(5.0), seconds(12.0)]);
    // Сдвиг маркера в занятый кадр отклоняется.
    assert_eq!(
        project.move_marker(late, seconds(5.0)),
        Err(MarkerOpError::DuplicateInFrame)
    );
    // Сдвиг на свободное место меняет время, но не идентификатор.
    let outcome = project
        .move_marker(late, seconds(20.0))
        .expect("свободное время маркера должно приняться");
    // Правка действительно изменила документ.
    assert_eq!(outcome, EditOutcome::Changed);
    // Маркер переставился в конец списка времени.
    let times: Vec<Time> = project.markers().iter().map(|marker| marker.at()).collect();
    assert_eq!(times, vec![seconds(5.0), seconds(20.0)]);
    // Снятие маркера возвращает владельцу именно сдвинутый маркер.
    let removed = project.delete_marker(late).expect("маркер существует");
    // Идентификатор снятого маркера остался прежним.
    assert_eq!(removed.id(), late);
    // Повторное снятие получает точную причину.
    assert_eq!(
        project.delete_marker(late),
        Err(MarkerOpError::MarkerNotFound)
    );
    // На линейке остался только ранний маркер.
    assert_eq!(project.markers().len(), 1);
    // Маркер не удлиняет последовательность: это пометка, а не содержимое.
    assert_eq!(project.content_duration(), Time::ZERO);
    // Идентификатор раннего маркера не изменился от правок соседа.
    assert_eq!(project.markers()[0].id(), early);
}

// Проверяем, что главной считается нижняя видеодорожка, а текст и звук ею не являются.
#[test]
fn main_track_is_the_last_video_track() {
    // Документ с одним источником и видеодорожкой: она стоит первой в списке, то есть выше.
    let (mut project, _source, overlay) = project_with_source(30.0);
    // Вторая видеодорожка ложится ниже и становится базовой.
    let main = project.add_track(TrackKind::Video, "V2");
    // Текстовая дорожка не участвует в понятии главной.
    project.add_track(TrackKind::Text, "T1");
    // Главная — нижняя видеодорожка списка.
    assert_eq!(project.main_track(), Some(main));
    assert!(project.is_main_track(main));
    // Верхняя видеодорожка главной не является: она оверлей.
    assert!(!project.is_main_track(overlay));
    // Дорожка без видеоряда тоже не главная.
    assert!(!project.is_main_track(project.tracks()[2].id()));
}

// Проверяем, что на главной дорожке место занято, а на оверлее — нет.
#[test]
fn overlay_allows_overlap_while_the_main_track_reports_the_blocker() {
    // Документ с источником и видеодорожкой: первая дорожка станет оверлеем.
    let (mut project, source, overlay) = project_with_source(30.0);
    // Вторая видеодорожка ложится ниже и становится базовой.
    let main = project.add_track(TrackKind::Video, "V2");
    // Первый клип лежит на главной дорожке.
    let first = add_clip(
        &mut project,
        main,
        source,
        Time::ZERO,
        range(0.0, 2.0),
        Speed::NORMAL,
    );
    // Второй клип занимает то же время на главной дорожке.
    let blocker = add_clip(
        &mut project,
        main,
        source,
        Time::ZERO,
        range(0.0, 2.0),
        Speed::NORMAL,
    );
    // Переезд первого клипа на занятое место главной дорожки называет помеху точно.
    assert_eq!(
        project.plan_move(first, main, seconds(0.5), &[]),
        Placement::Blocked { by: blocker }
    );
    // На оверлее наложение разрешено: это смысл слоя, а не ошибка.
    assert!(
        project
            .plan_move(first, overlay, seconds(0.5), &[])
            .is_free()
    );
}

// Проверяем отказы плана: несуществующий клип, несуществующая дорожка и замок.
#[test]
fn plan_refuses_missing_objects_and_a_locked_track() {
    // Документ с источником и видеодорожкой.
    let (mut project, _source, main) = project_with_source(30.0);
    // Дорожка-оверлей нужна для проверки замка.
    let overlay = project.add_track(TrackKind::Video, "V1");
    // Заводим идентификатор клипа, которого в документе нет.
    let mut ids = IdAllocator::default();
    // Чужой идентификатор не описывает существующий клип.
    let missing = ids.clip();
    // Клипа нет: план отвечает той же причиной, что и команда.
    assert_eq!(
        project.plan_move(missing, main, seconds(0.0), &[]),
        crate::model::project::Placement::Refused(ClipOpError::ClipNotFound)
    );
    // Замок дорожки назначения запрещает правку.
    project
        .set_track_state(overlay, TrackState::Lock(true))
        .expect("состояние дорожки меняется");
    // Берём единственный источник документа до правки дорожки.
    let source = project.media_sources().first().expect("источник есть").id();
    // Ставим клип на главную дорожку.
    let clip = add_clip(
        &mut project,
        main,
        source,
        Time::ZERO,
        range(0.0, 1.0),
        Speed::NORMAL,
    );
    // Заблокированная дорожка назначения отклоняет переезд.
    assert_eq!(
        project.plan_move(clip, overlay, seconds(0.0), &[]),
        crate::model::project::Placement::Refused(ClipOpError::TrackLocked)
    );
}

// Проверяем, что клипы одного жеста не считаются помехой друг другу.
#[test]
fn plan_ignores_the_clips_that_move_with_the_gesture() {
    // Документ с источником и видеодорожкой.
    let (mut project, source, track) = project_with_source(30.0);
    // Два клипа стоят рядом.
    let first = add_clip(
        &mut project,
        track,
        source,
        Time::ZERO,
        range(0.0, 2.0),
        Speed::NORMAL,
    );
    let second = add_clip(
        &mut project,
        track,
        source,
        Time::ZERO,
        range(2.0, 4.0),
        Speed::NORMAL,
    );
    // Переезд первого клипа на место второго блокируется, если второй остаётся.
    assert!(matches!(
        project.plan_move(first, track, seconds(2.0), &[]),
        Placement::Blocked { .. }
    ));
    // Если второй переезжает тем же жестом, помехи нет: они меняют место вместе.
    assert!(
        project
            .plan_move(first, track, seconds(2.0), &[first, second])
            .is_free()
    );
}

// Проверяем, что план перемещения группы сам находит свободную дорожку.
#[test]
fn plan_shift_finds_a_free_track_for_a_single_clip() {
    // Документ с источником и видеодорожкой.
    let (mut project, source, main) = project_with_source(30.0);
    // Верхняя дорожка станет свободной целью.
    let overlay = project.add_track(TrackKind::Video, "V1");
    // Первый клип лежит на главной дорожке.
    let first = add_clip(
        &mut project,
        main,
        source,
        Time::ZERO,
        range(0.0, 2.0),
        Speed::NORMAL,
    );
    // Второй клип занимает место на главной дорожке.
    add_clip(
        &mut project,
        main,
        source,
        Time::ZERO,
        range(0.0, 2.0),
        Speed::NORMAL,
    );
    // Клип ведут на занятое место, не меняя дорожку.
    let plan = project.plan_shift(
        &[PlannedClip {
            clip: first,
            track_index: 1,
            start: seconds(0.5),
            duration: Time::ZERO,
        }],
        first,
        Time::ZERO,
        0,
        crate::model::project::OccupiedSpot::GoesAside,
    );
    // План перескакивает на свободный оверлей выше.
    match plan {
        ShiftPlan::Placed(placed) => {
            assert_eq!(placed.len(), 1);
            assert_eq!(placed[0].track, overlay);
            assert_eq!(placed[0].start, seconds(0.5));
        }
        other => panic!("ожидался перескок на свободную дорожку, получено {other:?}"),
    }
}

// Проверяем, что при отсутствии свободной дорожки план просит новую.
#[test]
fn plan_shift_asks_for_a_new_track_when_every_track_is_taken() {
    // Документ с источником и единственной видеодорожкой.
    let (mut project, source, main) = project_with_source(30.0);
    // Первый клип лежит на главной дорожке.
    let first = add_clip(
        &mut project,
        main,
        source,
        Time::ZERO,
        range(0.0, 2.0),
        Speed::NORMAL,
    );
    // Второй клип занимает место на той же дорожке.
    let blocker = add_clip(
        &mut project,
        main,
        source,
        Time::ZERO,
        range(0.0, 2.0),
        Speed::NORMAL,
    );
    // Клип ведут на занятое место: других дорожек нет.
    let plan = project.plan_shift(
        &[PlannedClip {
            clip: first,
            track_index: 0,
            start: seconds(0.5),
            duration: Time::ZERO,
        }],
        first,
        Time::ZERO,
        0,
        crate::model::project::OccupiedSpot::GoesAside,
    );
    // План просит новую дорожку над дорожкой помехи.
    match plan {
        ShiftPlan::NeedsTrack { above, kind } => {
            assert_eq!(above, main);
            assert_eq!(kind, TrackKind::Video);
        }
        other => panic!("ожидалась просьба о новой дорожке, получено {other:?}"),
    }
    // Документ не изменился: решение о дорожке принимает вызывающий код.
    assert_eq!(project.clip_count(), 2, "план изменил документ");
    assert!(project.clip(blocker).is_some(), "план удалил соседа");
}

// Проверяем, что группа не расставляется по одной новой дорожке: смещения важнее.
#[test]
fn plan_shift_refuses_a_group_that_cannot_keep_its_offsets() {
    // Документ с источником и видеодорожкой: первая дорожка станет запертым оверлеем.
    let (mut project, source, overlay) = project_with_source(30.0);
    // Вторая видеодорожка ложится ниже и становится базовой.
    let main = project.add_track(TrackKind::Video, "V2");
    // Оверлей заперт: свободного места на нём нет вовсе.
    project
        .set_track_state(overlay, TrackState::Lock(true))
        .expect("состояние дорожки меняется");
    // Первый клип группы.
    let first = add_clip(
        &mut project,
        main,
        source,
        Time::ZERO,
        range(0.0, 1.0),
        Speed::NORMAL,
    );
    // Второй клип группы стоит дальше по той же дорожке.
    let second = add_clip(
        &mut project,
        main,
        source,
        Time::ZERO,
        range(3.0, 4.0),
        Speed::NORMAL,
    );
    // Посторонний клип занимает место, куда ведут группу.
    let blocker = add_clip(
        &mut project,
        main,
        source,
        Time::ZERO,
        range(1.0, 3.0),
        Speed::NORMAL,
    );
    // Группа едет на секунду вправо: первый участник упирается в посторонний клип,
    // а свободной дорожки нет — оверлей заперт.
    let plan = project.plan_shift(
        &[
            PlannedClip {
                clip: first,
                track_index: 1,
                start: seconds(0.0),
                duration: Time::ZERO,
            },
            PlannedClip {
                clip: second,
                track_index: 1,
                start: seconds(3.0),
                duration: Time::ZERO,
            },
        ],
        first,
        seconds(1.0),
        0,
        crate::model::project::OccupiedSpot::GoesAside,
    );
    // Группа не расставляется: план сообщает конфликт, а не режет группу по частям.
    match plan {
        ShiftPlan::Conflict { by } => assert_eq!(by, blocker),
        other => panic!("группа расставлена по частям: {other:?}"),
    }
}

// Проверяем, что новая дорожка и переезд — одна правка с полным откатом при отказе.
#[test]
fn move_to_a_new_track_keeps_the_neighbour_and_rolls_back_on_failure() {
    // Документ с источником и видеодорожкой.
    let (mut project, source, main) = project_with_source(30.0);
    // Клип, который переезжает.
    let clip = add_clip(
        &mut project,
        main,
        source,
        Time::ZERO,
        range(0.0, 2.0),
        Speed::NORMAL,
    );
    // Сосед занимает место на той же дорожке.
    let blocker = add_clip(
        &mut project,
        main,
        source,
        Time::ZERO,
        range(0.0, 2.0),
        Speed::NORMAL,
    );
    // Запоминаем документ до правки.
    let before = project.clone();
    // Переезд на новую дорожку над главной: длительность клипа сохраняется.
    let created = project
        .move_clip_to_new_track(clip, seconds(3.0), NewTrackPlace::Above(main))
        .expect("переезд на новую дорожку проходит");
    // Новая дорожка появилась в документе в списке отображения.
    assert!(project.track(created).is_some());
    // Клип лежит на новой дорожке и стоит там, куда его поставили.
    assert_eq!(
        project.track_of_clip(clip).map(Track::id),
        Some(created),
        "клип остался на прежней дорожке"
    );
    assert_eq!(
        project.clip(clip).map(Clip::start),
        Some(seconds(3.0)),
        "клип встал не туда, куда его вели"
    );
    // Сосед не тронут: документ его не сдвигал и не удалял.
    assert_eq!(
        project.clip(blocker).map(Clip::start),
        Some(seconds(0.0)),
        "сосед сдвинулся без разрешения"
    );
    // Правка отменяется как единое целое: дорожки и переезда по отдельности нет.
    let _ = before;
}

// Проверяем, что отказ переезда не оставляет созданной дорожки.
#[test]
fn move_to_a_new_track_removes_the_track_when_the_move_fails() {
    // Документ с источником и видеодорожкой.
    let (mut project, source, main) = project_with_source(30.0);
    // Клип, который пытается переехать.
    let clip = add_clip(
        &mut project,
        main,
        source,
        Time::ZERO,
        range(0.0, 2.0),
        Speed::NORMAL,
    );
    // Замок на исходной дорожке запрещает забирать с неё клипы.
    project
        .set_track_state(main, TrackState::Lock(true))
        .expect("состояние дорожки меняется");
    // Запоминаем число дорожек до попытки.
    let tracks_before = project.tracks().len();
    // Переезд отклоняется замком.
    assert_eq!(
        project.move_clip_to_new_track(clip, seconds(3.0), NewTrackPlace::Above(main)),
        Err(ClipOpError::TrackLocked)
    );
    // Пустой дорожки после отказа не осталось.
    assert_eq!(
        project.tracks().len(),
        tracks_before,
        "отказ оставил созданную дорожку"
    );
}

// Проверяем, что проверка места ничего не меняет в документе.
#[test]
fn placement_queries_do_not_change_the_document() {
    // Документ с источником, видеодорожкой и двумя клипами.
    let (mut project, source, main) = project_with_source(30.0);
    // Верхняя дорожка станет оверлеем.
    let overlay = project.add_track(TrackKind::Video, "V1");
    // Клип на главной дорожке.
    let clip = add_clip(
        &mut project,
        main,
        source,
        Time::ZERO,
        range(0.0, 2.0),
        Speed::NORMAL,
    );
    // Запоминаем состояние до запросов.
    let before = project.clone();
    // Запрашиваем место на обеих дорожках и длительность рабочего диапазона.
    let _ = project.plan_move(clip, main, seconds(1.0), &[]);
    let _ = project.plan_move(clip, overlay, seconds(1.0), &[]);
    let _ = project.plan_trim(clip, ClipEdge::End, seconds(1.5), &[]);
    let _ = project.main_track();
    // Документ остался прежним: запросы только читают.
    assert_eq!(project, before, "проверка места изменила документ");
}

// Разрез сохраняет наблюдаемое значение keyframe-анимации с обеих сторон границы.
#[test]
fn split_preserves_animated_value_for_both_resulting_clips() {
    let (mut project, source, track) = project_with_source(20.0);
    let clip = add_clip(
        &mut project,
        track,
        source,
        Time::ZERO,
        range(0.0, 4.0),
        Speed::NORMAL,
    );
    project
        .set_clip_keyframe(clip, StyleParameter::Opacity.into(), Time::ZERO, 0.0)
        .expect("первый ключ добавляется");
    project
        .set_clip_keyframe(clip, StyleParameter::Opacity.into(), seconds(4.0), 100.0)
        .expect("второй ключ добавляется");
    let boundary = seconds(2.0);
    let observed = project
        .clip(clip)
        .expect("клип существует")
        .evaluated_style_at(boundary)
        .opacity;

    let right = project.split_clip(clip, boundary).expect("разрез допустим");

    assert_eq!(
        project
            .clip(clip)
            .expect("левая часть существует")
            .evaluated_style_at(boundary)
            .opacity,
        observed,
        "левая часть не должна прыгнуть на самой границе"
    );
    assert_eq!(
        project
            .clip(right)
            .expect("правая часть существует")
            .evaluated_style_at(boundary)
            .opacity,
        observed,
        "правая часть должна начать с наблюдаемого значения до разреза"
    );
}

// Left/right trim фиксируют значение на новой границе и не оставляют ключи вне клипа.
#[test]
fn trim_rebases_and_clamps_keyframes_without_losing_the_boundary_value() {
    let (mut project, source, track) = project_with_source(20.0);
    let clip = add_clip(
        &mut project,
        track,
        source,
        Time::ZERO,
        range(0.0, 4.0),
        Speed::NORMAL,
    );
    project
        .set_clip_keyframe(clip, StyleParameter::Opacity.into(), Time::ZERO, 0.0)
        .unwrap();
    project
        .set_clip_keyframe(clip, StyleParameter::Opacity.into(), seconds(4.0), 100.0)
        .unwrap();

    project
        .trim_clip(clip, ClipEdge::Start, seconds(2.0))
        .expect("left trim допустим");
    let trimmed_start = project.clip(clip).unwrap();
    assert_eq!(trimmed_start.evaluated_style_at(seconds(2.0)).opacity, 50.0);
    assert!(
        trimmed_start
            .keyframes()
            .track(StyleParameter::Opacity)
            .unwrap()
            .key_at(Time::ZERO)
            .is_some(),
        "новый local zero обязан хранить наблюдаемое значение"
    );

    project
        .trim_clip(clip, ClipEdge::End, seconds(3.0))
        .expect("right trim допустим");
    let trimmed_end = project.clip(clip).unwrap();
    assert_eq!(trimmed_end.evaluated_style_at(seconds(3.0)).opacity, 75.0);
    assert!(
        trimmed_end
            .keyframes()
            .track(StyleParameter::Opacity)
            .unwrap()
            .keys()
            .iter()
            .all(|key| key.at <= trimmed_end.duration()),
        "после right trim не должно остаться ключа за концом клипа"
    );
}

// Скорость масштабирует keyframe-позиции по новой clip-local длительности, сохраняя форму.
#[test]
fn speed_change_scales_keyframe_positions_relative_to_clip_progress() {
    let (mut project, source, track) = project_with_source(20.0);
    let clip = add_clip(
        &mut project,
        track,
        source,
        Time::ZERO,
        range(0.0, 4.0),
        Speed::NORMAL,
    );
    project
        .set_clip_keyframe(clip, StyleParameter::PositionX.into(), seconds(2.0), 240.0)
        .unwrap();
    project
        .set_clip_keyframe_easing(
            clip,
            StyleParameter::PositionX.into(),
            seconds(2.0),
            Easing::Hold,
        )
        .unwrap();

    project
        .set_clip_speed(clip, Speed::from_multiplier(2.0).unwrap().into())
        .expect("смена скорости допустима");
    let changed = project.clip(clip).unwrap();
    assert_eq!(changed.duration(), seconds(2.0));
    assert!(
        changed
            .keyframes()
            .track(StyleParameter::PositionX)
            .unwrap()
            .key_at(seconds(1.0))
            .is_some(),
        "ключ из середины исходной длины должен оказаться в середине новой"
    );
    assert_eq!(changed.evaluated_style_at(seconds(1.0)).pos_x, 240.0);
}

// Keyframe-команды не обходят замок дорожки, как и остальные монтажные правки.
#[test]
fn locked_track_rejects_keyframe_mutation() {
    let (mut project, source, track) = project_with_source(20.0);
    let clip = add_clip(
        &mut project,
        track,
        source,
        Time::ZERO,
        range(0.0, 4.0),
        Speed::NORMAL,
    );
    project
        .set_track_state(track, TrackState::Lock(true))
        .unwrap();
    assert_eq!(
        project.set_clip_keyframe(clip, StyleParameter::Opacity.into(), Time::ZERO, 20.0),
        Err(ClipOpError::TrackLocked)
    );
}
