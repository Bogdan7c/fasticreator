//! Воспроизводимые наборы данных для интерфейса: документ проекта по сценарию.
//! Правило шага: панели и виджеты не создают демо-данные сами, они получают их из набора.
//! Набор — это данные, а не второй документ: он собирается из тех же типов модели.
//!
//! Библиотека карточек из набора ушла: карточки библиотеки — это источники документа,
//! а не отдельный каталог. Поэтому набор описывает только документ, а панель библиотеки
//! показывает то, что в нём действительно лежит.

// Подмодуль документов наборов: содержимое таймлайнов по сценарием.
mod documents;
// Подмодуль синтетических больших документов: по нему шаг 20 измеряет стоимость кадра.
mod stress;

// Импортируем путь: ключ разработчика может задать файл настроек компоновки.
use std::path::PathBuf;
// Импортируем размер окна: ключ разработчика может задать размер проверяемого окна.
use egui::Vec2;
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
    #[cfg(test)]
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

// Запрос разработчика на запуск окна: набор данных и условия показа.
// Ключи условий — механизм разработки и проверок, а не настройка пользователя:
// поэтому они живут рядом с выбором набора, а не в панелях.
#[derive(Debug, Clone, PartialEq)]
pub struct RunRequest {
    // Набор данных: `None` означает набор по умолчанию.
    pub fixture: Option<FixtureId>,
    // Размер окна в точках: нужен, чтобы снять окно при заданном размере из приёмки.
    pub window_size: Option<Vec2>,
    // Путь файла настроек рабочего пространства: так проверка не трогает настройки пользователя.
    pub workspace_path: Option<PathBuf>,
    /// Файл проекта, который открывается сразу после запуска.
    pub project_path: Option<PathBuf>,
}

// Что просит командная строка при запуске приложения.
#[derive(Debug, Clone, PartialEq)]
// Перечисляем честные исходы разбора аргументов.
pub enum CliRequest {
    // Запуск окна: набор данных и условия показа.
    Run(RunRequest),
    // Показать справку со списком наборов и выйти без окна.
    ShowFixtures,
}

// Текст справки со списком наборов: его же печатаем при ошибке разбора.
pub fn usage() -> String {
    // Начинаем с названия приложения и строки запуска.
    let mut text = String::from(
        // Строка запуска перечисляет ключи разработки и справку.
        "Fasticut\nUsage: fasticut [<project file>] [--fixture <name>] [--window <WxH>] [--workspace <file>]\n\
         \x20      fasticut --list-fixtures\n\
         Fixtures:\n",
    );
    // Перечисляем все наборы с ключом и назначением.
    for id in FixtureId::ALL {
        // Добавляем строку вида «clips-with-gaps  <назначение>».
        text.push_str(&format!("  {:<16} {}\n", id.token(), id.purpose()));
    }
    // Возвращаем готовый текст справки.
    text
}

// Разбираем аргументы запуска: без флагов открываем набор по умолчанию.
pub fn parse_args(args: &[String]) -> Result<CliRequest, String> {
    // Идём по аргументам слева направо и читаем первый значимый флаг.
    let mut index = 0;
    // Явный выбор набора остаётся пустым, пока разработчик не назвал ключ.
    let mut requested: Option<FixtureId> = None;
    // Размер окна: его называют, когда окно нужно снять при заданном размере.
    let mut window_size: Option<Vec2> = None;
    // Путь настроек компоновки: его называют, чтобы проверка не меняла настройки пользователя.
    let mut workspace_path: Option<PathBuf> = None;
    // Файл проекта указывают без ключа: так его передаёт и файловый менеджер.
    let mut project_path: Option<PathBuf> = None;
    // Пока аргументы не закончились, разбираем текущий.
    while index < args.len() {
        // Берём очередной аргумент по индексу.
        let arg = args[index].as_str();
        // Справка по списку наборов завершает запуск без окна.
        if arg == "--list-fixtures" || arg == "--help" || arg == "-h" {
            // Возвращаем намерение показать список наборов.
            return Ok(CliRequest::ShowFixtures);
        }
        // Разбор формы «--fixture=name» с ключом внутри одного аргумента.
        if let Some(token) = arg.strip_prefix("--fixture=") {
            // Проверяем ключ набора без догадок.
            requested = Some(FixtureId::from_token(token).ok_or_else(|| unknown_fixture(token))?);
            // Переходим к следующему аргументу.
            index += 1;
            // Продолжаем разбор остальных аргументов.
            continue;
        }
        // Разбор формы «--fixture name» с ключом в следующем аргументе.
        if arg == "--fixture" {
            // Значение обязано идти сразу за флагом.
            let Some(token) = args.get(index + 1) else {
                // Сообщаем точную причину отказа без молчаливого запуска.
                return Err(format!("--fixture needs a name.\n{}", usage()));
            };
            // Проверяем ключ набора из следующего аргумента.
            requested = Some(FixtureId::from_token(token).ok_or_else(|| unknown_fixture(token))?);
            // Пропускаем разобранный флаг вместе со значением.
            index += 2;
            // Продолжаем разбор остальных аргументов.
            continue;
        }
        // Разбор формы «--window=1200x640» с размером внутри одного аргумента.
        if let Some(token) = arg.strip_prefix("--window=") {
            // Разбираем размер без догадок: непонятный размер отвергается.
            window_size = Some(parse_window_size(token)?);
            // Переходим к следующему аргументу.
            index += 1;
            // Продолжаем разбор остальных аргументов.
            continue;
        }
        // Разбор формы «--window 1200x640» с размером в следующем аргументе.
        if arg == "--window" {
            // Значение обязано идти сразу за флагом.
            let Some(token) = args.get(index + 1) else {
                // Сообщаем точную причину отказа без молчаливого запуска.
                return Err(format!("--window needs a size like 1200x640.\n{}", usage()));
            };
            // Разбираем размер из следующего аргумента.
            window_size = Some(parse_window_size(token)?);
            // Пропускаем разобранный флаг вместе со значением.
            index += 2;
            // Продолжаем разбор остальных аргументов.
            continue;
        }
        // Разбор формы «--workspace=/path/to/workspace.toml».
        if let Some(token) = arg.strip_prefix("--workspace=") {
            // Запоминаем путь файла настроек рабочего пространства.
            workspace_path = Some(PathBuf::from(token));
            // Переходим к следующему аргументу.
            index += 1;
            // Продолжаем разбор остальных аргументов.
            continue;
        }
        // Разбор формы «--workspace /path/to/workspace.toml».
        if arg == "--workspace" {
            // Значение обязано идти сразу за флагом.
            let Some(token) = args.get(index + 1) else {
                // Сообщаем точную причину отказа без молчаливого запуска.
                return Err(format!("--workspace needs a file path.\n{}", usage()));
            };
            // Запоминаем путь файла настроек рабочего пространства.
            workspace_path = Some(PathBuf::from(token));
            // Пропускаем разобранный флаг вместе со значением.
            index += 2;
            // Продолжаем разбор остальных аргументов.
            continue;
        }
        if !arg.starts_with('-') && project_path.is_none() {
            project_path = Some(PathBuf::from(arg));
            index += 1;
            continue;
        }
        // Любой незнакомый аргумент отвергаем с подсказкой.
        return Err(format!("Unknown argument {arg:?}.\n{}", usage()));
    }
    // Собираем запрос запуска: набор и условия показа окна.
    Ok(CliRequest::Run(RunRequest {
        // Набор данных: ключ разработчика или набор по умолчанию.
        fixture: requested,
        // Размер окна, если его назвали.
        window_size,
        // Путь настроек компоновки, если его назвали.
        workspace_path,
        project_path,
    }))
}

// Разбираем размер окна вида «1200x640».
fn parse_window_size(token: &str) -> Result<Vec2, String> {
    // Разделяем строку по букве «x»: другого разделителя у размера нет.
    let (width, height) = token
        // Ищем разделитель размера.
        .split_once('x')
        // Без разделителя размер непонятен.
        .ok_or_else(|| {
            format!(
                "Window size {token:?} must look like 1200x640.\n{}",
                usage()
            )
        })?;
    // Разбираем ширину как число точек.
    let width: f32 = width
        // Понятное число превращается в точки, непонятное отвергается.
        .parse()
        // Сообщаем причину отказа с подсказкой.
        .map_err(|_| format!("Window width {width:?} is not a number.\n{}", usage()))?;
    // Разбираем высоту как число точек.
    let height: f32 = height
        // Понятное число превращается в точки, непонятное отвергается.
        .parse()
        // Сообщаем причину отказа с подсказкой.
        .map_err(|_| format!("Window height {height:?} is not a number.\n{}", usage()))?;
    // Размер обязан быть положительным: окно нулевого размера не имеет смысла.
    if !(width > 0.0 && height > 0.0) {
        // Сообщаем причину отказа с подсказкой.
        return Err(format!(
            "Window size {token:?} must be positive.\n{}",
            usage()
        ));
    }
    // Отдаём разобранный размер окна.
    Ok(Vec2::new(width, height))
}

// Ошибка неизвестного ключа набора с перечнем доступных вариантов.
fn unknown_fixture(token: &str) -> String {
    // Собираем сообщение из неверного ключа и полной справки.
    format!("Unknown fixture {token:?}.\n{}", usage())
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
    #[cfg(test)]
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

// Тесты наборов: проверяем назначение каждого сценария и разбор аргументов.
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
    fn plain_argument_is_the_project_to_open() {
        let parse = |args: &[&str]| {
            parse_args(&args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>())
        };
        let Ok(CliRequest::Run(run)) = parse(&["/tmp/film.fcut", "--workspace", "/tmp/ws.toml"])
        else {
            panic!("project path must be accepted");
        };
        assert_eq!(run.project_path, Some(PathBuf::from("/tmp/film.fcut")));
        assert_eq!(run.workspace_path, Some(PathBuf::from("/tmp/ws.toml")));
        assert!(
            parse(&["a.fcut", "b.fcut"]).is_err(),
            "one window — one project"
        );
        assert!(parse(&["--film.fcut"]).is_err());
    }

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

    // Проверяем, что выбор набора в командной строке не угадывается, а проверяется.
    #[test]
    // Тест разбора аргументов запуска.
    fn cli_selects_fixture_by_exact_token() {
        // Собираем запрос запуска из ответа разбора: проверяем только выбранный набор.
        let fixture_of = |args: &[&str]| run_request(args).fixture;
        // Пустой список аргументов открывает набор по умолчанию.
        assert_eq!(fixture_of(&[]), None);
        // Форма с отдельным значением выбирает запрошенный набор.
        assert_eq!(
            fixture_of(&["--fixture", "short-clips"]),
            Some(FixtureId::ShortClips)
        );
        // Форма со знаком равенства выбирает тот же набор.
        assert_eq!(
            fixture_of(&["--fixture=mixed-media"]),
            Some(FixtureId::MixedMedia)
        );
        // Вертикальный набор тоже выбирается ключом.
        assert_eq!(
            fixture_of(&["--fixture=vertical"]),
            Some(FixtureId::Vertical)
        );
        // Дробная частота выбирается тем же публичным CLI-маршрутом.
        assert_eq!(
            fixture_of(&["--fixture", "fractional-fps"]),
            Some(FixtureId::FractionalFrameRate)
        );
        // Список наборов выводится без запуска окна.
        assert_eq!(
            parse_args(&["--list-fixtures".to_string()]),
            Ok(CliRequest::ShowFixtures)
        );
        // Неизвестный ключ набора отвергается с текстом ошибки.
        assert!(parse_args(&["--fixture=nope".to_string()]).is_err());
        // Флаг без значения отвергается, а не открывает окно молча.
        assert!(parse_args(&["--fixture".to_string()]).is_err());
    }

    // Проверяем, что ключи разработки задают размер окна и файл настроек компоновки.
    #[test]
    fn cli_reads_development_keys() {
        // Размер окна задаётся и отдельным значением, и знаком равенства.
        let separate = run_request(&["--window", "1200x640"]);
        // Размер разобран в точки.
        assert_eq!(separate.window_size, Some(Vec2::new(1200.0, 640.0)));
        // Та же форма со знаком равенства даёт тот же размер.
        let inline = run_request(&["--window=1920x1080"]);
        // Сверяем разобранный размер.
        assert_eq!(inline.window_size, Some(Vec2::new(1920.0, 1080.0)));
        // Путь настроек компоновки тоже принимается обеими формами.
        let workspace = run_request(&["--workspace", "/tmp/check.toml"]);
        // Сверяем разобранный путь.
        assert_eq!(
            workspace.workspace_path,
            Some(std::path::PathBuf::from("/tmp/check.toml"))
        );
        // Ключи можно совмещать с выбором набора.
        let all = run_request(&[
            "--fixture=vertical",
            "--window=800x427",
            "--workspace=/tmp/w.toml",
        ]);
        // Сверяем набор данных.
        assert_eq!(all.fixture, Some(FixtureId::Vertical));
        // Сверяем размер окна.
        assert_eq!(all.window_size, Some(Vec2::new(800.0, 427.0)));
        // Сверяем путь настроек.
        assert_eq!(
            all.workspace_path,
            Some(std::path::PathBuf::from("/tmp/w.toml"))
        );
        // Непонятный размер окна отвергается с причиной.
        assert!(parse_args(&["--window=wide".to_string()]).is_err());
        // Нулевой размер окна тоже отвергается.
        assert!(parse_args(&["--window=0x640".to_string()]).is_err());
        // Ключ без значения отвергается, а не открывает окно молча.
        assert!(parse_args(&["--workspace".to_string()]).is_err());
    }

    // Разбираем аргументы и достаём запрос запуска: тесты проверяют его поля.
    fn run_request(args: &[&str]) -> RunRequest {
        // Переводим строки в вид, который принимает разбор.
        let owned: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
        // Разбор обязан пройти, а исход обязан быть запуском окна.
        let Ok(CliRequest::Run(run)) = parse_args(&owned) else {
            // И справка, и отказ разбора означают, что ключи разбираются неверно.
            panic!("ожидался запуск окна по аргументам {args:?}");
        };
        // Отдаём разобранный запрос запуска.
        run
    }
}
