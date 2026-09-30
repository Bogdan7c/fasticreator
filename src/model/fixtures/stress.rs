//! Синтетические большие документы: дорожки, клипы и источники для измерений шага 20.
//!
//! Эти наборы существуют ради одного вопроса: зависит ли стоимость кадра от размера документа
//! или от того, что видно на экране. Поэтому здесь нет ни одного «красивого» сценария — только
//! много однотипных объектов, собранных теми же командами документа, что и остальные наборы.
//!
//! Наборы сознательно дешёвы по источникам: тысячи клипов берут материал из одного файла.
//! Повторное использование источника создаёт новый клип, а не новый файл, поэтому документ
//! с тысячами клипов не обязан тащить тысячи источников — а набор «большая библиотека» делает
//! обратное и проверяет как раз источники.
//!
//! Ни один набор не является проверкой декодера: интерфейс рисует синтетические кадры,
//! а настоящих медиавычислений здесь нет.

// Импортируем вид содержимого источника: видео и звук наполняют разные дорожки.
use crate::model::media::MediaKind;
// Импортируем типы документа: описание клипа, проект, скорость и вид дорожки.
use crate::model::project::{ClipSpec, Project, Speed, TrackKind};
// Импортируем настройки проекта: большие наборы идут с обычными настройками.
use crate::model::settings::ProjectSettings;
// Импортируем точное время и полуоткрытые интервалы.
use crate::model::time::{Time, TimeRange};

// Число дорожек набора «много дорожек»: заметно больше того, что помещается в панель.
pub(super) const MANY_TRACKS_COUNT: usize = 240;
// Число клипов на каждой дорожке набора «много дорожек».
pub(super) const MANY_TRACKS_CLIPS: usize = 3;
// Длительность одного клипа набора «много дорожек» в секундах.
const MANY_TRACKS_CLIP_SECS: f64 = 0.5;
// Число клипов одной дорожки набора «тысячи клипов».
pub(super) const MANY_CLIPS_COUNT: usize = 3_000;
// Длительность одного клипа набора «тысячи клипов» в секундах.
const MANY_CLIPS_CLIP_SECS: f64 = 0.5;
// Число источников набора «большая библиотека».
pub(super) const BIG_LIBRARY_SOURCES: usize = 2_500;
// Длительность источника набора «большая библиотека» в секундах.
const BIG_LIBRARY_SOURCE_SECS: f64 = 4.0;

// Переводим секунды набора в точное время документа.
fn secs(value: f64) -> Time {
    // Наборы пишутся в секундах для читаемости, документ хранит тики.
    Time::try_from_secs_f64(value).expect("секунды набора заданы неверно")
}

// Собираем полуоткрытый интервал набора из секунд.
fn range(start_secs: f64, end_secs: f64) -> TimeRange {
    // Интервалы набора корректны по построению: иначе это ошибка набора данных.
    TimeRange::new(secs(start_secs), secs(end_secs)).expect("интервал набора задан неверно")
}

// Добавляем источник набора и возвращаем его идентификатор.
fn add_source(
    // Документ, которому принадлежит источник.
    project: &mut Project,
    // Имя источника: оно же становится подписью клипа.
    name: &str,
    // Вид содержимого источника.
    kind: MediaKind,
    // Полная длительность материала в секундах.
    duration_secs: f64,
) -> crate::model::ids::MediaId {
    // Отказ означает ошибку набора данных, а не ожидаемое поведение.
    project
        .add_media_source(name, kind, secs(duration_secs))
        .expect("источник набора собран неверно")
}

// Ставим на дорожку медиаклип от начала источника.
fn add_media_clip(
    // Документ набора.
    project: &mut Project,
    // Дорожка, на которую встаёт клип.
    track: crate::model::ids::TrackId,
    // Источник, из которого берётся материал.
    source: crate::model::ids::MediaId,
    // Подпись клипа.
    name: &str,
    // Начало клипа на таймлайне в секундах.
    start_secs: f64,
    // Длительность клипа в секундах.
    duration_secs: f64,
) -> crate::model::ids::ClipId {
    // Поток выбирается видом источника: клип звукового файла берёт волну, а не кадры.
    let stream = project
        .media_source(source)
        .expect("источник набора существует")
        .kind();
    // Материал берётся с начала источника: наборы не режут файлы.
    let spec = ClipSpec::media(
        // Подпись клипа.
        name,
        // Ссылка на источник вместо копии файла.
        source,
        // Диапазон клипа на таймлайне.
        range(start_secs, start_secs + duration_secs),
        // Точка входа в материал.
        Time::ZERO,
        // Наборы используют обычную скорость.
        Speed::NORMAL,
    )
    // Поток клипа обязан быть у источника: у звукового файла нет кадров.
    .with_stream(stream);
    // Отказ означает ошибку набора данных: набор обязан грузиться тестом.
    project
        .add_clip(track, spec)
        .expect("медиаклип набора собран неверно")
}

// Ставим на дорожку текстовый клип без медиаисточника.
fn add_text_clip(
    // Документ набора.
    project: &mut Project,
    // Дорожка, на которую встаёт текст.
    track: crate::model::ids::TrackId,
    // Подпись клипа и его текст.
    name: &str,
    // Начало клипа на таймлайне в секундах.
    start_secs: f64,
    // Конец клипа на таймлайне в секундах.
    end_secs: f64,
) {
    // Текст живёт прямо в документе: источника у него нет.
    let spec = ClipSpec::text(name, name, range(start_secs, end_secs));
    // Отказ означает ошибку набора данных.
    project
        .add_clip(track, spec)
        .expect("текстовый клип набора собран неверно");
}

// Документ с большим числом дорожек: строки таймлайна проверяются на виртуализацию.
//
// Клипов здесь немного — по три на дорожку. Документ тяжёл именно числом строк: панель обязана
// рисовать те строки, что видны, и не обходить остальные на каждой отрисовке.
pub(super) fn many_tracks_project() -> Project {
    // Набор использует настройки проекта по умолчанию.
    let mut project = Project::new(ProjectSettings::default());
    // Материал берут два источника на весь документ: видео и звук.
    let video_source = add_source(
        &mut project,
        "Stress clip.mp4",
        MediaKind::Video,
        MANY_TRACKS_CLIP_SECS,
    );
    // Звуковой источник длится столько же, сколько клип.
    let audio_source = add_source(
        &mut project,
        "Stress tone.wav",
        MediaKind::Audio,
        MANY_TRACKS_CLIP_SECS,
    );
    // Видео и звук ссылаются на свои источники, текст не ссылается ни на что.
    for index in 0..MANY_TRACKS_COUNT {
        // Вид дорожки чередуется: панель проверяется на разной высоте строк.
        let kind = match index % 3 {
            // Каждая третья дорожка текстовая и потому узкая.
            2 => TrackKind::Text,
            // Каждая вторая из оставшихся несёт звук.
            1 => TrackKind::Audio,
            // Остальные дорожки видео.
            _ => TrackKind::Video,
        };
        // Дорожка получает номер в подписи: так видно, что рисуется именно она.
        let track = project.add_track(kind, &format!("T{index}"));
        // Клипы идут подряд, начиная с нуля.
        for clip_index in 0..MANY_TRACKS_CLIPS {
            // Начало клипа считается номером, умноженным на длительность.
            let start = clip_index as f64 * MANY_TRACKS_CLIP_SECS;
            // Текстовые дорожки получают текст, остальные — материал.
            if kind == TrackKind::Text {
                // Титр называет дорожку и клип.
                add_text_clip(
                    &mut project,
                    track,
                    &format!("Title {index}-{clip_index}"),
                    start,
                    start + MANY_TRACKS_CLIP_SECS,
                );
                // Дальше по этому циклу ставить нечего.
                continue;
            }
            // Источник выбирается видом дорожки.
            let source = match kind {
                // Звуковая дорожка берёт волну.
                TrackKind::Audio => audio_source,
                // Видео и текст: видео берёт кадры.
                _ => video_source,
            };
            // Подпись клипа повторяет имя источника.
            let name = match kind {
                // Звуковая дорожка подписана своим файлом.
                TrackKind::Audio => "Stress tone.wav",
                // Видеодорожка подписана своим файлом.
                _ => "Stress clip.mp4",
            };
            // Клип ставится на дорожку.
            add_media_clip(
                &mut project,
                track,
                source,
                name,
                start,
                MANY_TRACKS_CLIP_SECS,
            );
        }
    }
    // Возвращаем собранный документ.
    project
}

// Документ с тысячами клипов: одна дорожка плотно забита короткими клипами.
//
// Вторая дорожка нарочно длинная и состоит из одного клипа: именно с ней связано требование
// «длинный offscreen-клип не генерирует тысячи невидимых миниатюр». Кадры такой плашки считаются
// от её видимой ширины, а не от длительности материала.
pub(super) fn many_clips_project() -> Project {
    // Набор использует настройки проекта по умолчанию.
    let mut project = Project::new(ProjectSettings::default());
    // Видеодорожка несёт все короткие клипы.
    let video = project.add_track(TrackKind::Video, "V1");
    // Один короткий источник обслуживает все клипы: повторный клип даёт новый ClipId.
    let source = add_source(
        &mut project,
        "Shot.mp4",
        MediaKind::Video,
        MANY_CLIPS_CLIP_SECS,
    );
    // Выкладываем клипы вплотную по всему документу.
    for index in 0..MANY_CLIPS_COUNT {
        // Начало клипа считается номером, умноженным на длительность.
        let start = index as f64 * MANY_CLIPS_CLIP_SECS;
        // Имя клипа нумеруется по порядку.
        let name = format!("Shot {}.mp4", index + 1);
        // Клип ставится настоящей командой документа.
        add_media_clip(
            &mut project,
            video,
            source,
            &name,
            start,
            MANY_CLIPS_CLIP_SECS,
        );
    }
    // Длительность всего документа равна сумме клипов.
    let total_secs = MANY_CLIPS_COUNT as f64 * MANY_CLIPS_CLIP_SECS;
    // Аудиодорожка состоит из одного длинного клипа под всеми кадрами.
    let audio = project.add_track(TrackKind::Audio, "A1");
    // Источник музыки длится весь документ.
    let music = add_source(&mut project, "Bed.wav", MediaKind::Audio, total_secs);
    // Длинный клип начинается с нуля и покрывает документ целиком.
    add_media_clip(&mut project, audio, music, "Bed.wav", 0.0, total_secs);
    // Возвращаем собранный документ.
    project
}

// Документ с большой библиотекой: тысячи источников и всего пара клипов.
//
// Так разделяются размер документа и объём библиотеки: монтаж здесь крошечный, а каталог
// источников большой. Панель библиотеки обязана запрашивать миниатюры только у видимых карточек,
// иначе два с половиной тысяч источников превратились бы в две с половиной тысяч запросов.
pub(super) fn big_library_project() -> Project {
    // Набор использует настройки проекта по умолчанию.
    let mut project = Project::new(ProjectSettings::default());
    // Часть источников видео, часть — звук: обе вкладки библиотеки получают содержимое.
    for index in 0..BIG_LIBRARY_SOURCES {
        // Каждый третий источник — звуковой.
        let kind = if index % 3 == 2 {
            MediaKind::Audio
        } else {
            MediaKind::Video
        };
        // Имя источника нумеруется и называет свой вид.
        let name = match kind {
            MediaKind::Audio => format!("Library audio {index}.wav"),
            MediaKind::Video => format!("Library clip {index}.mp4"),
        };
        // Источник ставится в документ: карточка библиотеки показывает именно его.
        add_source(&mut project, &name, kind, BIG_LIBRARY_SOURCE_SECS);
    }
    // Видеодорожка несёт один клип: монтаж нарочно крошечный.
    let video = project.add_track(TrackKind::Video, "V1");
    // Клип берёт материал первого видеоисточника документа.
    let first_video = project
        .media_sources()
        .iter()
        .find(|source| source.kind() == MediaKind::Video)
        .map(|source| source.id())
        .expect("набор добавил хотя бы один видеоисточник");
    // Клип занимает начало документа.
    add_media_clip(
        &mut project,
        video,
        first_video,
        "Library clip 0.mp4",
        0.0,
        BIG_LIBRARY_SOURCE_SECS,
    );
    // Звуковая дорожка несёт клип первого звукового источника.
    let audio = project.add_track(TrackKind::Audio, "A1");
    // Первый звук набора.
    let first_audio = project
        .media_sources()
        .iter()
        .find(|source| source.kind() == MediaKind::Audio)
        .map(|source| source.id())
        .expect("набор добавил хотя бы один звуковой источник");
    // Звуковой клип идёт вместе с видео.
    add_media_clip(
        &mut project,
        audio,
        first_audio,
        "Library audio 2.wav",
        0.0,
        BIG_LIBRARY_SOURCE_SECS,
    );
    // Возвращаем собранный документ.
    project
}
