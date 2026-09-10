//! Документы наборов данных: содержимое таймлайна каждого сценария подготовки.
//! Файл держит только дорожки, клипы и длительности: без egui и без карточек библиотеки.

// Импортируем типы документа из модели проекта.
use crate::model::project::{Clip, Project, Track, TrackKind};
// Число коротких клипов приходит из корня наборов: оно общее с каталогом.
use super::SHORT_CLIP_COUNT;

// Длительность эталонного ролика: сохраняет текущий вид приложения без изменений.
const DEMO_CLIP_SECS: f64 = 184.0;
// Рабочий диапазон линейки эталонного набора: как в исходном виде.
const DEMO_RULER_SECS: f64 = 540.0;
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

// Эталонный документ: четыре дорожки, длинный ролик, музыка и пустые подписи.
pub(super) fn demo_project() -> Project {
    // Первая текстовая дорожка остаётся пустой, как на референсе.
    let caption = Track::new(TrackKind::Text, "");
    // Вторая текстовая дорожка тоже пуста: под будущие эффекты.
    let effect = Track::new(TrackKind::Text, "");
    // Видеодорожка названа так же, как в исходном виде.
    let mut video = Track::new(TrackKind::Video, "Cover");
    // Кладём единственный длинный клип из начала таймлайна.
    video.clips.push(Clip::new(
        // Имя клипа повторяет имя исходного файла.
        "Charlie Puth & Selena Gomez - We Don't Talk Anymore [Official Live Performance].mp4",
        // Клип начинается с нулевой секунды.
        0.0,
        // Длительность совпадает с эталонным роликом.
        DEMO_CLIP_SECS,
    ));
    // Аудиодорожка без имени: как в исходном виде.
    let mut audio = Track::new(TrackKind::Audio, "");
    // Кладём музыкальный клип той же длины.
    audio.clips.push(Clip::new(
        // Имя клипа повторяет имя исходного файла.
        "[Non Copyrighted Music] @JoakimKarud - Great Days [R&B].mp3",
        // Клип начинается с нулевой секунды.
        0.0,
        // Длительность совпадает с видео, чтобы дорожки были ровными.
        DEMO_CLIP_SECS,
    ));
    // Собираем дорожки сверху вниз в исходном порядке.
    Project {
        // Порядок дорожек повторяет текущий вид приложения.
        tracks: vec![caption, effect, video, audio],
        // Линейка показывает рабочий диапазон исходного вида.
        duration_secs: DEMO_RULER_SECS,
    }
}

// Документ с пробелами: три клипа видео, подписи и звук по тем же местам.
pub(super) fn clips_with_gaps_project() -> Project {
    // Верхняя текстовая дорожка несёт подпись поверх второго клипа.
    let mut caption = Track::new(TrackKind::Text, "");
    // Подпись живёт ровно на втором клипе.
    caption.clips.push(Clip::new(
        // Нейтральное имя подписи.
        "Caption 1",
        // Подпись начинается со второго клипа.
        GAP_SECOND_START_SECS,
        // Длительность подписи совпадает со вторым клипом.
        GAP_SECOND_END_SECS - GAP_SECOND_START_SECS,
    ));
    // Видеодорожка с тремя клипами и двумя пробелами.
    let mut video = Track::new(TrackKind::Video, "V1");
    // Первый клип идёт от нуля до конца первой четверти.
    video
        .clips
        .push(Clip::new("Clip 1.mp4", 0.0, GAP_FIRST_END_SECS));
    // Второй клип стартует после первого пробела.
    video.clips.push(Clip::new(
        // Имя второго клипа.
        "Clip 2.mp4",
        // Начало второго клипа.
        GAP_SECOND_START_SECS,
        // Длительность второго клипа.
        GAP_SECOND_END_SECS - GAP_SECOND_START_SECS,
    ));
    // Третий клип идёт после второго пробела.
    video.clips.push(Clip::new(
        // Имя третьего клипа.
        "Clip 3.mp4",
        // Начало третьего клипа.
        GAP_THIRD_START_SECS,
        // Длительность третьего клипа до конца проекта.
        GAP_PROJECT_SECS - GAP_THIRD_START_SECS,
    ));
    // Аудиодорожка повторяет первые два клипа: проверяем парные дорожки.
    let mut audio = Track::new(TrackKind::Audio, "A1");
    // Первый звук идёт вместе с первым клипом.
    audio
        .clips
        .push(Clip::new("Clip 1.wav", 0.0, GAP_FIRST_END_SECS));
    // Второй звук идёт вместе со вторым клипом.
    audio.clips.push(Clip::new(
        // Имя второго звука.
        "Clip 2.wav",
        // Начало второго звука совпадает с видео.
        GAP_SECOND_START_SECS,
        // Длительность второго звука совпадает с видео.
        GAP_SECOND_END_SECS - GAP_SECOND_START_SECS,
    ));
    // Собираем документ из трёх дорожек.
    Project {
        // Порядок: подписи, видео, звук.
        tracks: vec![caption, video, audio],
        // Длительность покрывает последний клип.
        duration_secs: GAP_PROJECT_SECS,
    }
}

// Документ из коротких клипов: плитка вплотную у начала таймлайна.
pub(super) fn short_clips_project() -> Project {
    // Видеодорожка несёт все короткие клипы.
    let mut video = Track::new(TrackKind::Video, "V1");
    // Раскладываем клипы подряд, без пробелов.
    for index in 0..SHORT_CLIP_COUNT {
        // Начало клипа считаем как номер, умноженный на длительность.
        let start_secs = index as f64 * SHORT_CLIP_SECS;
        // Имя клипа нумеруем по порядку.
        let name = format!("Cut {}.mp4", index + 1);
        // Добавляем клип в конец дорожки.
        video
            .clips
            .push(Clip::new(&name, start_secs, SHORT_CLIP_SECS));
    }
    // Аудиодорожка идёт одной непрерывной дорожкой под всей плиткой.
    let mut audio = Track::new(TrackKind::Audio, "A1");
    // Длительность звука равна всей плитке.
    let audio_secs = SHORT_CLIP_COUNT as f64 * SHORT_CLIP_SECS;
    // Кладём единственный музыкальный клип.
    audio.clips.push(Clip::new("Bed.wav", 0.0, audio_secs));
    // Собираем документ из двух дорожек.
    Project {
        // Порядок: видео сверху, звук снизу.
        tracks: vec![video, audio],
        // Линейка заканчивается концом плитки.
        duration_secs: audio_secs,
    }
}

// Документ смешанного типа: видео, две звуковые дорожки и две текстовые.
pub(super) fn mixed_media_project() -> Project {
    // Верхняя текстовая дорожка несёт титр в начале.
    let mut title = Track::new(TrackKind::Text, "T1");
    // Титр начинается сразу после старта ролика.
    title
        .clips
        .push(Clip::new("Title", 0.0, MIXED_TITLE_END_SECS));
    // Нижняя текстовая дорожка несёт субтитр в середине.
    let mut subtitle = Track::new(TrackKind::Text, "T2");
    // Субтитр занимает свою часть ролика.
    subtitle.clips.push(Clip::new(
        // Нейтральное имя субтитра.
        "Subtitle",
        // Начало субтитра.
        MIXED_SUBTITLE_START_SECS,
        // Длительность субтитра.
        MIXED_SUBTITLE_END_SECS - MIXED_SUBTITLE_START_SECS,
    ));
    // Видеодорожка несёт основной ролик.
    let mut video = Track::new(TrackKind::Video, "V1");
    // Ролик занимает весь проект.
    video
        .clips
        .push(Clip::new("Interview.mp4", 0.0, MIXED_VIDEO_SECS));
    // Первая звуковая дорожка несёт голос.
    let mut voice = Track::new(TrackKind::Audio, "A1");
    // Голос идёт вместе с роликом.
    voice
        .clips
        .push(Clip::new("Voice.wav", 0.0, MIXED_VIDEO_SECS));
    // Вторая звуковая дорожка несёт музыку.
    let mut music = Track::new(TrackKind::Audio, "A2");
    // Музыка идёт вместе с роликом.
    music
        .clips
        .push(Clip::new("Music.wav", 0.0, MIXED_VIDEO_SECS));
    // Приглушаем музыку как отдельное доменное состояние дорожки.
    music.muted = true;
    // Собираем документ из пяти дорожек.
    Project {
        // Порядок: два текста, видео, голос, музыка.
        tracks: vec![title, subtitle, video, voice, music],
        // Линейка покрывает ролик целиком.
        duration_secs: MIXED_VIDEO_SECS,
    }
}
