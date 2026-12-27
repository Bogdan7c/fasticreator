//! Воспроизводимые наборы данных для интерфейса: документ проекта по сценарию.
//! Правило шага: панели и виджеты не создают демо-данные сами, они получают их из набора.
//! Набор — это данные, а не второй документ: он собирается из тех же типов модели.
//!
//! Библиотека карточек из набора ушла: карточки библиотеки — это источники документа,
//! а не отдельный каталог. Поэтому набор описывает только документ, а панель библиотеки
//! показывает то, что в нём действительно лежит.

// Подмодуль документов наборов: содержимое таймлайнов по сценарием.
#[expect(clippy::expect_used, reason = "сценарии встроены и проверены тестами")]
mod documents;
// Подмодуль синтетических больших документов: по нему шаг 20 измеряет стоимость кадра.
#[expect(clippy::expect_used, reason = "сценарии встроены и проверены тестами")]
mod stress;

// Импортируем тип проекта из модели.
use crate::model::project::Project;
// Импортируем настройки проекта: у пустого набора они тоже должны быть честными.
use crate::model::settings::ProjectSettings;

// Число коротких клипов в наборе: достаточно, чтобы увидеть плитку вплотную.
// Константа общая для документа и каталога этого набора.
const SHORT_CLIP_COUNT: usize = 6;

// Идентификатор набора данных, который открывает приложение.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
// Перечисляем наборы нейтральными именами шага подготовки.
pub enum FixtureId {
    // Текущий эталонный вид приложения: открывается без аргументов.
    Demo,
    // Пустой проект без дорожек: проверка пустых состояний панелей.
    EmptyProject,
    // Несколько клипов с пробелами на таймлайне: проверка пауз между клипами.
    ClipsWithGaps,
    // Короткие клипы: проверка геометрии на малых длительностях.
    ShortClips,
    // Видео, аудио и текст вместе: рабочий сценарий монтажа.
    MixedMedia,
    // Вертикальный проект: проверка геометрии кадра 1080×1920.
    Vertical,
    // Точная телевизионная частота 30000/1001: окно проверяет 29.97 fps без float-округления.
    FractionalFrameRate,
    // Много дорожек: строки таймлайна проверяются на виртуализацию.
    ManyTracks,
    // Тысячи коротких клипов и один длинный offscreen-клип: видимая часть вместо документа.
    ManyClips,
    // Тысячи источников документа: библиотека проверяется на виртуализацию запросов.
    BigLibrary,
}

// Реализация списка, ключей и разбора набора.
impl FixtureId {
    // Все доступные наборы в порядке показа разработчику.
    pub const ALL: [Self; 10] = [
        // Эталонный вид открывается первым как набор по умолчанию.
        Self::Demo,
        // Пустой проект.
        Self::EmptyProject,
        // Клипы с пробелами.
        Self::ClipsWithGaps,
        // Короткие клипы.
        Self::ShortClips,
        // Смешанные дорожки.
        Self::MixedMedia,
        // Вертикальный проект.
        Self::Vertical,
        // Проект с вещательной дробной частотой.
        Self::FractionalFrameRate,
        // Синтетические большие документы шага 20 идут последними: они для измерений,
        // а не для повседневного просмотра.
        Self::ManyTracks,
        // Тысячи клипов на одной дорожке.
        Self::ManyClips,
        // Тысячи источников в библиотеке.
        Self::BigLibrary,
    ];

    // Набор, который открывается без аргументов: он сохраняет текущий вид.
    #[cfg(any(test, feature = "test-support"))]
    pub fn default_id() -> Self {
        // Эталонный вид остаётся поведением по умолчанию.
        Self::Demo
    }

    // Ключ набора для командной строки в нижнем регистре.
    pub fn token(&self) -> &'static str {
        // Возвращаем короткий ключ по варианту.
        match self {
            // Ключ эталонного вида.
            Self::Demo => "demo",
            // Ключ пустого проекта.
            Self::EmptyProject => "empty",
            // Ключ набора с пробелами.
            Self::ClipsWithGaps => "clips-with-gaps",
            // Ключ коротких клипов.
            Self::ShortClips => "short-clips",
            // Ключ смешанных дорожек.
            Self::MixedMedia => "mixed-media",
            // Ключ вертикального проекта.
            Self::Vertical => "vertical",
            // Ключ точной телевизионной частоты.
            Self::FractionalFrameRate => "fractional-fps",
            // Ключ набора с большим числом дорожек.
            Self::ManyTracks => "many-tracks",
            // Ключ набора с тысячами клипов.
            Self::ManyClips => "many-clips",
            // Ключ набора с большой библиотекой.
            Self::BigLibrary => "big-library",
        }
    }

    // Назначение набора: его показывает справка и документация шага.
    pub fn purpose(&self) -> &'static str {
        // Возвращаем короткое объяснение по варианту.
        match self {
            // Назначение эталонного вида.
            Self::Demo => "Reference look: four tracks, one long video clip and one audio clip",
            // Назначение пустого проекта.
            Self::EmptyProject => "Empty document without tracks: empty panel states",
            // Назначение набора с пробелами.
            Self::ClipsWithGaps => "Three video clips with gaps plus captions and audio",
            // Назначение коротких клипов.
            Self::ShortClips => "Back-to-back sub-second clips at the timeline start",
            // Назначение смешанных дорожек.
            Self::MixedMedia => "Video, two audio tracks and two text tracks with content",
            // Назначение вертикального проекта.
            Self::Vertical => "Vertical 1080x1920 project: frame-aware layout checks",
            // Назначение дробной частоты: окно показывает timecode и transport 29.97 fps.
            Self::FractionalFrameRate => {
                "30000/1001 project: 29.97fps transport and timecode checks"
            }
            // Назначение синтетического набора дорожек.
            Self::ManyTracks => "Synthetic workload: 240 tracks with short clips",
            // Назначение синтетического набора клипов.
            Self::ManyClips => {
                "Synthetic workload: thousands of clips plus one long offscreen clip"
            }
            // Назначение синтетической библиотеки.
            Self::BigLibrary => "Synthetic workload: thousands of document sources",
        }
    }

    // Разбираем ключ набора без догадок: неизвестный ключ отвергает вызывающий код.
    pub fn from_token(token: &str) -> Option<Self> {
        // Ищем точное совпадение по всем известным ключам.
        Self::ALL
            .into_iter()
            .find(|candidate| candidate.token() == token)
    }
}

// Готовый набор данных: документ проекта по сценарию.
#[derive(Debug, Clone)]
pub struct Fixture {
    // Документ набора: настройки, источники, дорожки и клипы.
    project: Project,
}

// Реализация загрузки набора и доступа к документу.
impl Fixture {
    // Загружаем набор по идентификатору: единственная точка создания демо-данных.
    pub fn load(id: FixtureId) -> Self {
        // Собираем документ под выбранный сценарий.
        Self {
            // Документ сценария.
            project: project_for(id),
        }
    }

    // Набор по умолчанию: то, что открывается без аргументов запуска.
    #[cfg(any(test, feature = "test-support"))]
    pub fn default_fixture() -> Self {
        // Делегируем загрузку набору по умолчанию.
        Self::load(FixtureId::default_id())
    }

    // Забираем документ набора: так он попадает единственному владельцу — контроллеру.
    pub fn into_project(self) -> Project {
        // Передаём владение документом вызывающему коду.
        self.project
    }
}

// Собираем документ под выбранный сценарий.
fn project_for(id: FixtureId) -> Project {
    // Разводим сценарии по отдельным конструкторам документа.
    match id {
        // Эталонный вид повторяет текущее приложение один в один.
        FixtureId::Demo => documents::demo_project(),
        // Пустой проект без дорожек, но с честными настройками проекта.
        FixtureId::EmptyProject => Project::new(ProjectSettings::default()),
        // Несколько клипов с пробелами.
        FixtureId::ClipsWithGaps => documents::clips_with_gaps_project(),
        // Короткие клипы у начала таймлайна.
        FixtureId::ShortClips => documents::short_clips_project(),
        // Видео, аудио и текст вместе.
        FixtureId::MixedMedia => documents::mixed_media_project(),
        // Вертикальный проект 1080×1920.
        FixtureId::Vertical => documents::vertical_project(),
        // Точная частота 30000/1001 без float-приближения.
        FixtureId::FractionalFrameRate => documents::fractional_frame_rate_project(),
        // Синтетический документ из множества дорожек.
        FixtureId::ManyTracks => stress::many_tracks_project(),
        // Синтетический документ из тысяч клипов.
        FixtureId::ManyClips => stress::many_clips_project(),
        // Синтетический документ с большой библиотекой.
        FixtureId::BigLibrary => stress::big_library_project(),
    }
}

// Тесты наборов: проверяем назначение каждого сценария.
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    use super::*;

    // Импортируем вид материала: библиотека показывает источники документа по видам.
    use crate::model::media::MediaKind;
    // Импортируем тип дорожки для проверки состава смешанного набора.
    use crate::model::project::TrackKind;
    // Импортируем нулевое точное время для проверки положительной длины набора.
    use crate::model::time::Time;

    // Загружаем документ набора — так же, как это делает приложение.
    fn load(id: FixtureId) -> Project {
        // Набор отдаёт владение документом; снаружи доступен только этот путь.
        Fixture::load(id).into_project()
    }

    // Считаем источники документа по виду: этим библиотека наполняет свои вкладки.
    fn sources_of_kind(project: &Project, kind: MediaKind) -> usize {
        // Перебираем источники документа и считаем подходящие по виду.
        project
            .media_sources()
            .iter()
            .filter(|source| source.kind() == kind)
            .count()
    }

    // Проверяем, что каждый сценарий грузится и отвечает своему назначению.
    #[test]
    // Тест содержимого наборов.
    fn every_fixture_matches_its_purpose() {
        // Пустой проект не должен нести ни дорожек, ни источников.
        let empty = load(FixtureId::EmptyProject);
        assert!(empty.tracks().is_empty());
        assert!(empty.media_sources().is_empty());
        // Набор с пробелами обязан иметь паузы между клипами.
        let gaps = load(FixtureId::ClipsWithGaps);
        let video = &gaps.tracks()[1];
        assert!(video.clips()[1].start() > video.clips()[0].end());
        // Короткие клипы должны быть короче секунды и стоять вплотную.
        let short = load(FixtureId::ShortClips);
        let shots = &short.tracks()[0];
        assert_eq!(shots.clips().len(), SHORT_CLIP_COUNT);
        assert!(
            shots
                .clips()
                .iter()
                .all(|clip| clip.duration().as_secs_f64() < 1.0)
        );
        assert_eq!(shots.clips()[0].end(), shots.clips()[1].start());
        // Смешанный набор обязан нести видео, аудио и текст.
        let mixed = load(FixtureId::MixedMedia);
        let kinds: Vec<TrackKind> = mixed.tracks().iter().map(|t| t.kind()).collect();
        assert!(kinds.contains(&TrackKind::Video));
        assert!(kinds.contains(&TrackKind::Audio));
        assert!(kinds.contains(&TrackKind::Text));
        // Библиотека смешанного набора наполняется источниками всех трёх видов.
        assert!(sources_of_kind(&mixed, MediaKind::Video) > 0);
        assert!(sources_of_kind(&mixed, MediaKind::Audio) > 0);
        // Текст в библиотеке источником не является: он живёт прямо в клипе.
        assert!(
            mixed
                .tracks()
                .iter()
                .filter(|track| track.kind() == TrackKind::Text)
                .flat_map(|track| track.clips())
                .all(|clip| clip.media_source().is_none())
        );
        // Эталонный набор обязан сохранять текущий вид приложения.
        let demo = load(FixtureId::Demo);
        assert_eq!(demo.tracks().len(), 4);
        assert_eq!(demo.clip_count(), 2);
        // Библиотека эталонного набора показывает оба материала проекта.
        assert_eq!(sources_of_kind(&demo, MediaKind::Video), 1);
        assert_eq!(sources_of_kind(&demo, MediaKind::Audio), 1);
    }

    // Проверяем, что вертикальный набор действительно вертикальный.
    #[test]
    // Тест вертикального проекта.
    fn vertical_fixture_is_vertical() {
        // Загружаем вертикальный набор.
        let vertical = load(FixtureId::Vertical);
        // Берём настройки проекта из документа.
        let size = vertical.settings().frame_size();
        // Утверждаем высоту кадра больше ширины.
        assert!(size.height() > size.width());
        // Утверждаем честную подпись настроек из данных документа.
        assert_eq!(vertical.settings().label(), "1080×1920 30fps");
        // Утверждаем, что в документе есть содержимое на всех дорожках.
        assert!(vertical.content_duration().as_secs_f64() > 0.0);
        // Библиотека вертикального набора показывает свой ролик.
        assert_eq!(sources_of_kind(&vertical, MediaKind::Video), 1);
    }

    // Проверяем, что набор 29.97 fps сохраняет точную дробь и положительную последовательность.
    #[test]
    fn fractional_frame_rate_fixture_keeps_its_exact_rate() {
        // Загружаем named fixture тем же путём, что и окно.
        let fractional = load(FixtureId::FractionalFrameRate);
        // Частота не подменена близким целым числом 30.
        assert_eq!(
            fractional.settings().frame_rate().ratio(),
            crate::model::rational::Rational::new(30_000, 1_001)
                .expect("телевизионная дробь допустима")
        );
        // Пользовательская подпись открытого проекта честно называет 29.97 fps.
        assert_eq!(fractional.settings().label(), "1920×1080 29.97fps");
        // Набор содержит материал, поэтому transport реально может двигать playhead.
        assert!(fractional.content_duration() > Time::ZERO);
    }

    // Проверяем синтетические наборы шага 20: они действительно большие, но собираются
    // теми же командами документа, что и остальные наборы.
    #[test]
    fn stress_fixtures_are_large_and_reachable() {
        // Набор дорожек несёт заметно больше строк, чем помещается в панель.
        let tracks = load(FixtureId::ManyTracks);
        assert_eq!(tracks.tracks().len(), stress::MANY_TRACKS_COUNT);
        assert_eq!(
            tracks.clip_count(),
            stress::MANY_TRACKS_COUNT * stress::MANY_TRACKS_CLIPS
        );
        // Набор клипов держит тысячи коротких клипов и один длинный звуковой клип.
        let clips = load(FixtureId::ManyClips);
        assert_eq!(clips.clip_count(), stress::MANY_CLIPS_COUNT + 1);
        // Длинный клип на месте и покрывает весь документ: он и есть offscreen-проверка.
        let audio = clips
            .tracks()
            .iter()
            .find(|track| track.kind() == TrackKind::Audio)
            .expect("набор с клипами несёт звуковую дорожку");
        assert_eq!(audio.clips().len(), 1);
        assert!(audio.clips()[0].duration() > Time::from_ticks(1_000_000_000));
        // Библиотека набора во много раз больше его монтажа и монтажа набора клипов.
        let library = load(FixtureId::BigLibrary);
        assert_eq!(library.media_sources().len(), stress::BIG_LIBRARY_SOURCES);
        assert_eq!(library.clip_count(), 2);
        // Клипы набора занимают один источник: документ и каталог источников — разные величины.
        assert!(clips.media_sources().len() < 4);
        // Синтетические наборы выбираются тем же ключом командной строки, что и остальные.
        assert_eq!(
            FixtureId::from_token("many-clips"),
            Some(FixtureId::ManyClips)
        );
        assert_eq!(
            FixtureId::from_token("many-tracks"),
            Some(FixtureId::ManyTracks)
        );
        assert_eq!(
            FixtureId::from_token("big-library"),
            Some(FixtureId::BigLibrary)
        );
    }

    // Проверяем, что длительность последовательности считается по содержимому, а не хранится.
    #[test]
    // Тест длительности проектов наборов.
    fn fixture_durations_come_from_content() {
        // Эталонный набор длится столько, сколько его ролик.
        let demo = load(FixtureId::Demo);
        assert!((demo.content_duration().as_secs_f64() - 184.0).abs() < 1e-9);
        // Набор с пробелами длится до конца третьего клипа.
        let gaps = load(FixtureId::ClipsWithGaps);
        assert!((gaps.content_duration().as_secs_f64() - 15.0).abs() < 1e-9);
        // Пустой набор не имеет длительности содержимого.
        let empty = load(FixtureId::EmptyProject);
        assert_eq!(empty.content_duration().ticks(), 0);
    }
}
