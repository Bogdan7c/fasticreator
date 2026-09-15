//! Документы наборов данных: содержимое таймлайна каждого сценария подготовки.
//! Файл держит только настройки проекта, дорожки и клипы: без egui и без карточек библиотеки.

// Импортируем устойчивые идентификаторы: сценарий адресует объекты значениями, а не позициями.
use crate::model::ids::{ClipId, MediaId, TrackId};
// Импортируем вид содержимого источника.
use crate::model::media::MediaKind;
// Импортируем типы документа: описание клипа, проект, скорость и вид дорожки.
use crate::model::project::{ClipSpec, Project, Speed, TrackKind, TrackState};
// Импортируем настройки проекта: кадр, частоту кадров и звук.
use crate::model::settings::{AudioSettings, FrameRate, FrameSize, ProjectSettings};
// Импортируем точное время и полуоткрытые интервалы.
use crate::model::time::{Time, TimeRange};

// Длительность эталонного ролика: сохраняет текущий вид приложения без изменений.
const DEMO_CLIP_SECS: f64 = 184.0;
// Конец первого клипа набора с пробелами: между клипами остаётся дырка.
const GAP_FIRST_END_SECS: f64 = 4.0;
// Начало второго клипа набора с пробелами.
const GAP_SECOND_START_SECS: f64 = 6.0;
// Конец второго клипа набора с пробелами.
const GAP_SECOND_END_SECS: f64 = 10.0;
// Начало третьего клипа набора с пробелами.
const GAP_THIRD_START_SECS: f64 = 11.0;
// Конец третьего клипа: длительность проекта набора с пробелами.
const GAP_PROJECT_SECS: f64 = 15.0;
// Длительность одного короткого клипа: меньше кадра на глаз при обычном зуме.
const SHORT_CLIP_SECS: f64 = 0.4;
// Длительность ролика набора «видео плюс аудио плюс текст».
const MIXED_VIDEO_SECS: f64 = 12.0;
// Конец титра в наборе смешанных дорожек.
const MIXED_TITLE_END_SECS: f64 = 4.5;
// Начало субтитра в наборе смешанных дорожек.
const MIXED_SUBTITLE_START_SECS: f64 = 5.0;
// Конец субтитра в наборе смешанных дорожек.
const MIXED_SUBTITLE_END_SECS: f64 = 8.0;
// Ширина вертикального кадра: набор проверяет геометрию нестандартного проекта.
const VERTICAL_FRAME_WIDTH: u32 = 1080;
// Высота вертикального кадра.
const VERTICAL_FRAME_HEIGHT: u32 = 1920;
// Длительность вертикального ролика.
const VERTICAL_CLIP_SECS: f64 = 8.0;
// Конец титра вертикального проекта.
const VERTICAL_TITLE_END_SECS: f64 = 3.0;
// Числитель телевизионной частоты 29.97 fps: дробь хранится без float-приближения.
const FRACTIONAL_FRAME_RATE_NUMERATOR: u32 = 30_000;
// Знаменатель телевизионной частоты 29.97 fps.
const FRACTIONAL_FRAME_RATE_DENOMINATOR: u32 = 1_001;
// Длительность ролика набора дробной частоты: положительная, чтобы transport мог шагать по кадрам.
const FRACTIONAL_CLIP_SECS: f64 = 8.0;

// Переводим секунды сценария в точное время документа.
fn secs(value: f64) -> Time {
    // Сценарии пишутся в секундах для читаемости, документ хранит тики.
    Time::try_from_secs_f64(value).expect("секунды сценария заданы неверно")
}

// Собираем полуоткрытый интервал сценария из секунд.
fn range(start_secs: f64, end_secs: f64) -> TimeRange {
    // Интервалы сценариев корректны по построению: иначе это ошибка набора данных.
    TimeRange::new(secs(start_secs), secs(end_secs)).expect("интервал сценария задан неверно")
}

// Добавляем медиаисточник сценария и возвращаем его идентификатор.
fn add_source(
    // Документ, которому принадлежит источник.
    project: &mut Project,
    // Имя файла источника: оно же становится подписью клипа.
    name: &str,
    // Вид содержимого источника.
    kind: MediaKind,
    // Полная длительность материала в секундах.
    duration_secs: f64,
) -> MediaId {
    // Отказ означает ошибку набора данных, а не ожидаемое поведение.
    project
        .add_media_source(name, kind, secs(duration_secs))
        .expect("источник сценария собран неверно")
}

// Ставим на дорожку медиаклип от начала источника.
fn add_media_clip(
    // Документ сценария.
    project: &mut Project,
    // Дорожка, на которую встаёт клип.
    track: TrackId,
    // Источник, из которого берётся материал.
    source: MediaId,
    // Подпись клипа: имя файла источника.
    name: &str,
    // Начало клипа на таймлайне в секундах.
    start_secs: f64,
    // Длительность клипа в секундах.
    duration_secs: f64,
) -> ClipId {
    // Поток выбирается видом источника: клип звукового файла берёт волну, а не кадры.
    let stream = project
        .media_source(source)
        .expect("источник сценария существует")
        .kind();
    // Материал берётся с начала источника: наборы не режут файлы.
    let spec = ClipSpec::media(
        // Подпись клипа.
        name,
        // Ссылка на источник вместо копии файла.
        source,
        // Диапазон клипа на таймлайне.
        range(start_secs, start_secs + duration_secs),
        // Точка входа в материал: наборы начинают с начала файла.
        Time::ZERO,
        // Сценарии используют обычную скорость.
        Speed::NORMAL,
    )
    .with_stream(stream);
    // Отказ означает ошибку набора данных: набор обязан грузиться тестом.
    project
        .add_clip(track, spec)
        .expect("медиаклип сценария собран неверно")
}

// Ставим на дорожку текстовый клип без медиаисточника.
fn add_text_clip(
    // Документ сценария.
    project: &mut Project,
    // Дорожка, на которую встаёт текст.
    track: TrackId,
    // Подпись клипа и его текст: у текста нет файла с другим именем.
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
        .expect("текстовый клип сценария собран неверно");
}

// Эталонный документ: четыре дорожки, длинный ролик, музыка и пустые подписи.
pub(super) fn demo_project() -> Project {
    // Документ открывается с настройками по умолчанию: 1920×1080 при 30 кадрах в секунду.
    let mut project = Project::new(ProjectSettings::default());
    // Первая текстовая дорожка остаётся пустой, как на референсе.
    project.add_track(TrackKind::Text, "");
    // Вторая текстовая дорожка тоже пуста: под будущие эффекты.
    project.add_track(TrackKind::Text, "");
    // Видеодорожка названа так же, как в исходном виде.
    let video = project.add_track(TrackKind::Video, "Cover");
    // Источник видеоролика длится столько же, сколько клип: материал берётся целиком.
    let video_source = add_source(
        // Документ набора.
        &mut project,
        // Имя файла повторяет имя исходного ролика.
        "Charlie Puth & Selena Gomez - We Don't Talk Anymore [Official Live Performance].mp4",
        // Видеофайл.
        MediaKind::Video,
        // Полная длительность материала.
        DEMO_CLIP_SECS,
    );
    // Кладём единственный длинный клип из начала таймлайна.
    add_media_clip(
        // Документ набора.
        &mut project,
        // Дорожка ролика.
        video,
        // Источник ролика.
        video_source,
        // Подпись клипа повторяет имя файла.
        "Charlie Puth & Selena Gomez - We Don't Talk Anymore [Official Live Performance].mp4",
        // Клип начинается с нулевой секунды.
        0.0,
        // Длительность совпадает с эталонным роликом.
        DEMO_CLIP_SECS,
    );
    // Аудиодорожка без имени: как в исходном виде.
    let audio = project.add_track(TrackKind::Audio, "");
    // Источник музыки длится столько же, сколько видеоролик.
    let audio_source = add_source(
        // Документ набора.
        &mut project,
        // Имя файла повторяет имя исходной музыки.
        "[Non Copyrighted Music] @JoakimKarud - Great Days [R&B].mp3",
        // Звуковой файл.
        MediaKind::Audio,
        // Полная длительность материала.
        DEMO_CLIP_SECS,
    );
    // Кладём музыкальный клип той же длины.
    add_media_clip(
        // Документ набора.
        &mut project,
        // Дорожка музыки.
        audio,
        // Источник музыки.
        audio_source,
        // Подпись клипа повторяет имя файла.
        "[Non Copyrighted Music] @JoakimKarud - Great Days [R&B].mp3",
        // Клип начинается с нулевой секунды.
        0.0,
        // Длительность совпадает с видео, чтобы дорожки были ровными.
        DEMO_CLIP_SECS,
    );
    // Возвращаем собранный документ: порядок дорожек повторяет текущий вид приложения.
    project
}

// Документ с пробелами: три клипа видео, подписи и звук по тем же местам.
pub(super) fn clips_with_gaps_project() -> Project {
    // Сценарий использует настройки проекта по умолчанию.
    let mut project = Project::new(ProjectSettings::default());
    // Верхняя текстовая дорожка несёт подпись поверх второго клипа.
    let caption = project.add_track(TrackKind::Text, "");
    // Подпись живёт ровно на втором клипе.
    add_text_clip(
        // Документ набора.
        &mut project,
        // Дорожка подписи.
        caption,
        // Нейтральное имя подписи.
        "Caption 1",
        // Подпись начинается со второго клипа.
        GAP_SECOND_START_SECS,
        // Подпись заканчивается вместе со вторым клипом.
        GAP_SECOND_END_SECS,
    );
    // Видеодорожка с тремя клипами и двумя пробелами.
    let video = project.add_track(TrackKind::Video, "V1");
    // Каждый клип берёт материал из своего файла: имена совпадают с подписями.
    let first_shot = add_source(
        &mut project,
        "Clip 1.mp4",
        MediaKind::Video,
        GAP_FIRST_END_SECS,
    );
    // Первый клип идёт от нуля до конца первой четверти.
    add_media_clip(
        &mut project,
        video,
        first_shot,
        "Clip 1.mp4",
        0.0,
        GAP_FIRST_END_SECS,
    );
    // Второй клип стартует после первого пробела.
    let second_shot = add_source(
        // Документ набора.
        &mut project,
        // Имя второго файла.
        "Clip 2.mp4",
        // Видеофайл.
        MediaKind::Video,
        // Длительность второго материала.
        GAP_SECOND_END_SECS - GAP_SECOND_START_SECS,
    );
    // Ставим второй клип на его место на таймлайне.
    add_media_clip(
        // Документ набора.
        &mut project,
        // Дорожка роликов.
        video,
        // Источник второго клипа.
        second_shot,
        // Подпись второго клипа.
        "Clip 2.mp4",
        // Начало второго клипа.
        GAP_SECOND_START_SECS,
        // Длительность второго клипа.
        GAP_SECOND_END_SECS - GAP_SECOND_START_SECS,
    );
    // Третий клип идёт после второго пробела.
    let third_shot = add_source(
        // Документ набора.
        &mut project,
        // Имя третьего файла.
        "Clip 3.mp4",
        // Видеофайл.
        MediaKind::Video,
        // Длительность третьего материала.
        GAP_PROJECT_SECS - GAP_THIRD_START_SECS,
    );
    // Ставим третий клип до конца проекта.
    add_media_clip(
        // Документ набора.
        &mut project,
        // Дорожка роликов.
        video,
        // Источник третьего клипа.
        third_shot,
        // Подпись третьего клипа.
        "Clip 3.mp4",
        // Начало третьего клипа.
        GAP_THIRD_START_SECS,
        // Длительность третьего клипа до конца проекта.
        GAP_PROJECT_SECS - GAP_THIRD_START_SECS,
    );
    // Аудиодорожка повторяет первые два клипа: проверяем парные дорожки.
    let audio = project.add_track(TrackKind::Audio, "A1");
    // Первый звук берёт материал из своего файла.
    let first_sound = add_source(
        &mut project,
        "Clip 1.wav",
        MediaKind::Audio,
        GAP_FIRST_END_SECS,
    );
    // Первый звук идёт вместе с первым клипом.
    add_media_clip(
        &mut project,
        audio,
        first_sound,
        "Clip 1.wav",
        0.0,
        GAP_FIRST_END_SECS,
    );
    // Второй звук берёт материал из своего файла.
    let second_sound = add_source(
        // Документ набора.
        &mut project,
        // Имя второго звука.
        "Clip 2.wav",
        // Звуковой файл.
        MediaKind::Audio,
        // Длительность второго звука.
        GAP_SECOND_END_SECS - GAP_SECOND_START_SECS,
    );
    // Второй звук идёт вместе со вторым клипом.
    add_media_clip(
        // Документ набора.
        &mut project,
        // Дорожка звука.
        audio,
        // Источник второго звука.
        second_sound,
        // Подпись второго звука.
        "Clip 2.wav",
        // Начало второго звука совпадает с видео.
        GAP_SECOND_START_SECS,
        // Длительность второго звука совпадает с видео.
        GAP_SECOND_END_SECS - GAP_SECOND_START_SECS,
    );
    // Возвращаем документ: порядок дорожек — подписи, видео, звук.
    project
}

// Документ из коротких клипов: плитка вплотную у начала таймлайна.
pub(super) fn short_clips_project() -> Project {
    // Сценарий использует настройки проекта по умолчанию.
    let mut project = Project::new(ProjectSettings::default());
    // Видеодорожка несёт все короткие клипы.
    let video = project.add_track(TrackKind::Video, "V1");
    // Раскладываем клипы подряд, без пробелов.
    for index in 0..super::SHORT_CLIP_COUNT {
        // Начало клипа считаем как номер, умноженный на длительность.
        let start_secs = index as f64 * SHORT_CLIP_SECS;
        // Имя клипа нумеруем по порядку.
        let name = format!("Cut {}.mp4", index + 1);
        // Каждый короткий клип берёт материал из своего файла той же длины.
        let source = add_source(&mut project, &name, MediaKind::Video, SHORT_CLIP_SECS);
        // Добавляем клип на его место на таймлайне.
        add_media_clip(
            &mut project,
            video,
            source,
            &name,
            start_secs,
            SHORT_CLIP_SECS,
        );
    }
    // Аудиодорожка идёт одной непрерывной дорожкой под всей плиткой.
    let audio = project.add_track(TrackKind::Audio, "A1");
    // Длительность звука равна всей плитке.
    let audio_secs = super::SHORT_CLIP_COUNT as f64 * SHORT_CLIP_SECS;
    // Кладём единственный музыкальный клип.
    let bed = add_source(&mut project, "Bed.wav", MediaKind::Audio, audio_secs);
    // Ставим звук от начала таймлайна.
    add_media_clip(&mut project, audio, bed, "Bed.wav", 0.0, audio_secs);
    // Возвращаем документ: видео сверху, звук снизу.
    project
}

// Документ смешанного типа: видео, две звуковые дорожки и две текстовые.
pub(super) fn mixed_media_project() -> Project {
    // Сценарий использует настройки проекта по умолчанию.
    let mut project = Project::new(ProjectSettings::default());
    // Верхняя текстовая дорожка несёт титр в начале.
    let title = project.add_track(TrackKind::Text, "T1");
    // Титр начинается сразу после старта ролика.
    add_text_clip(&mut project, title, "Title", 0.0, MIXED_TITLE_END_SECS);
    // Нижняя текстовая дорожка несёт субтитр в середине.
    let subtitle = project.add_track(TrackKind::Text, "T2");
    // Субтитр занимает свою часть ролика.
    add_text_clip(
        // Документ набора.
        &mut project,
        // Дорожка субтитра.
        subtitle,
        // Нейтральное имя субтитра.
        "Subtitle",
        // Начало субтитра.
        MIXED_SUBTITLE_START_SECS,
        // Конец субтитра.
        MIXED_SUBTITLE_END_SECS,
    );
    // Видеодорожка несёт основной ролик.
    let video = project.add_track(TrackKind::Video, "V1");
    // Источник ролика длится столько же, сколько клип.
    let interview = add_source(
        &mut project,
        "Interview.mp4",
        MediaKind::Video,
        MIXED_VIDEO_SECS,
    );
    // Ролик занимает весь проект.
    let interview_clip = add_media_clip(
        &mut project,
        video,
        interview,
        "Interview.mp4",
        0.0,
        MIXED_VIDEO_SECS,
    );
    // Первая звуковая дорожка несёт голос.
    let voice = project.add_track(TrackKind::Audio, "A1");
    // Источник голоса длится столько же, сколько ролик.
    let voice_source = add_source(
        &mut project,
        "Voice.wav",
        MediaKind::Audio,
        MIXED_VIDEO_SECS,
    );
    // Голос идёт вместе с роликом.
    let voice_clip = add_media_clip(
        &mut project,
        voice,
        voice_source,
        "Voice.wav",
        0.0,
        MIXED_VIDEO_SECS,
    );
    // Ролик и его голос — один материал в двух экземплярах: набор связывает их явно.
    // Соседство на таймлайне связью не является, поэтому связь ставит отдельная команда.
    project
        .link_clips(&[interview_clip, voice_clip])
        .expect("пара видео и звука связывается верно");
    // Вторая звуковая дорожка несёт музыку.
    let music = project.add_track(TrackKind::Audio, "A2");
    // Источник музыки длится столько же, сколько ролик.
    let music_source = add_source(
        &mut project,
        "Music.wav",
        MediaKind::Audio,
        MIXED_VIDEO_SECS,
    );
    // Музыка идёт вместе с роликом.
    add_media_clip(
        &mut project,
        music,
        music_source,
        "Music.wav",
        0.0,
        MIXED_VIDEO_SECS,
    );
    // Приглушаем музыку как отдельное доменное состояние дорожки.
    project
        .set_track_state(music, TrackState::Muted(true))
        .expect("музыкальная дорожка сценария существует");
    // Возвращаем документ: порядок дорожек — два текста, видео, голос, музыка.
    project
}

// Вертикальный документ: кадр 1080×1920 проверяет геометрию нестандартного проекта.
pub(super) fn vertical_project() -> Project {
    // Собираем настройки вертикального проекта: кадр перевёрнут, частота обычная.
    let settings = ProjectSettings::new(
        // Кадр 1080×1920.
        FrameSize::new(VERTICAL_FRAME_WIDTH, VERTICAL_FRAME_HEIGHT)
            .expect("размер вертикального кадра задан верно"),
        // Тридцать кадров в секунду.
        FrameRate::whole(30).expect("частота кадров сценария задана верно"),
        // Обычные параметры звука проекта задаются явно, как и кадр.
        AudioSettings::new(48_000, 2).expect("параметры звука сценария заданы верно"),
    );
    // Создаём документ с вертикальными настройками.
    let mut project = Project::new(settings);
    // Текстовая дорожка несёт титр вертикального ролика.
    let title = project.add_track(TrackKind::Text, "T1");
    // Титр виден в начале ролика.
    add_text_clip(&mut project, title, "Title", 0.0, VERTICAL_TITLE_END_SECS);
    // Видеодорожка несёт вертикальный ролик.
    let video = project.add_track(TrackKind::Video, "V1");
    // Источник ролика длится столько же, сколько клип.
    let vertical_source = add_source(
        &mut project,
        "Vertical.mp4",
        MediaKind::Video,
        VERTICAL_CLIP_SECS,
    );
    // Ролик занимает весь проект.
    add_media_clip(
        // Документ набора.
        &mut project,
        // Дорожка ролика.
        video,
        // Источник ролика.
        vertical_source,
        // Подпись клипа.
        "Vertical.mp4",
        // Ролик начинается с нуля.
        0.0,
        // Длительность ролика.
        VERTICAL_CLIP_SECS,
    );
    // Аудиодорожка идёт под роликом.
    let audio = project.add_track(TrackKind::Audio, "A1");
    // Источник звука длится столько же, сколько ролик.
    let bed = add_source(
        &mut project,
        "Bed.wav",
        MediaKind::Audio,
        VERTICAL_CLIP_SECS,
    );
    // Звук идёт вместе с вертикальным роликом.
    add_media_clip(&mut project, audio, bed, "Bed.wav", 0.0, VERTICAL_CLIP_SECS);
    // Возвращаем вертикальный документ.
    project
}

// Документ с телевизионной частотой 30000/1001: окно показывает и использует 29.97 fps.
pub(super) fn fractional_frame_rate_project() -> Project {
    // Берём обычный размер и параметры звука, меняя только частоту кадров проекта.
    let defaults = ProjectSettings::default();
    // Настройки собираются из проверенных доменных частей без float-округления 29.97.
    let settings = ProjectSettings::new(
        // Размер кадра сохраняет обычную геометрию панели.
        defaults.frame_size(),
        // Точная вещательная частота.
        FrameRate::new(
            FRACTIONAL_FRAME_RATE_NUMERATOR,
            FRACTIONAL_FRAME_RATE_DENOMINATOR,
        )
        .expect("частота дробного набора задана верно"),
        // Параметры звука не являются предметом этого набора.
        AudioSettings::default(),
    );
    // Создаём документ с точной частотой кадров.
    let mut project = Project::new(settings);
    // Одна видеодорожка достаточно показывает timecode и покадровый transport.
    let video = project.add_track(TrackKind::Video, "V1");
    // Источник ровно покрывает один ролик набора.
    let source = add_source(
        &mut project,
        "Fractional frame rate.mp4",
        MediaKind::Video,
        FRACTIONAL_CLIP_SECS,
    );
    // Клип начинается с нуля и создаёт положительную последовательность.
    add_media_clip(
        &mut project,
        video,
        source,
        "Fractional frame rate.mp4",
        0.0,
        FRACTIONAL_CLIP_SECS,
    );
    // Возвращаем готовый документ набора.
    project
}
