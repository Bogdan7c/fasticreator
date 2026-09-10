//! Воспроизводимые наборы данных для интерфейса: документ плюс каталог библиотеки.
//! Правило шага: панели и виджеты не создают демо-данные сами, они получают их из набора.
//! Набор — это данные, а не второй документ: он собирается из тех же типов модели.

// Подмодуль документов наборов: содержимое таймлайнов по сценариям.
mod documents;
// Подмодуль каталогов наборов: карточки библиотеки по сценариям.
mod catalogs;

// Импортируем путь: ключ разработчика может задать файл настроек компоновки.
use std::path::PathBuf;
// Импортируем размер окна: ключ разработчика может задать размер проверяемого окна.
use eframe::egui::Vec2;
// Импортируем каталог библиотеки из модели.
use crate::model::library::LibraryCatalog;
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
}

// Реализация списка, ключей и разбора набора.
impl FixtureId {
    // Все доступные наборы в порядке показа разработчику.
    pub const ALL: [Self; 6] = [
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
    ];

    // Набор, который открывается без аргументов: он сохраняет текущий вид.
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
        "OpenCut\nUsage: opencut [--fixture <name>] [--window <WxH>] [--workspace <file>]\n\
         \x20      opencut --list-fixtures\n\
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

// Готовый набор данных: документ проекта и каталог библиотеки.
#[derive(Debug, Clone)]
// Объявляем структуру набора с двумя владельцами данных.
pub struct Fixture {
    // Документ набора: настройки, источники, дорожки и клипы.
    project: Project,
    // Каталог карточек библиотеки для этого набора.
    library: LibraryCatalog,
}

// Реализация загрузки набора и доступа к его частям.
impl Fixture {
    // Загружаем набор по идентификатору: единственная точка создания демо-данных.
    pub fn load(id: FixtureId) -> Self {
        // Собираем документ и каталог под выбранный сценарий.
        Self {
            // Документ сценария.
            project: project_for(id),
            // Каталог библиотеки сценария.
            library: catalog_for(id),
        }
    }

    // Набор по умолчанию: то, что открывается без аргументов запуска.
    pub fn default_fixture() -> Self {
        // Делегируем загрузку набору по умолчанию.
        Self::load(FixtureId::default_id())
    }

    // Разбираем набор на две части: документ проекта и каталог библиотеки.
    // Так документ попадает единственному владельцу — контроллеру монтажа,
    // а каталог — бэкенду, который отдаёт его панели библиотеки.
    pub fn into_parts(self) -> (Project, LibraryCatalog) {
        // Передаём владение документом и каталогом вызывающему коду.
        (self.project, self.library)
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
    }
}

// Собираем каталог библиотеки под выбранный сценарий.
fn catalog_for(id: FixtureId) -> LibraryCatalog {
    // Разводим сценарии по отдельным конструкторам каталога.
    match id {
        // Эталонный вид сохраняет текущий набор карточек.
        FixtureId::Demo => catalogs::demo_library(),
        // Пустая библиотека без карточек.
        FixtureId::EmptyProject => LibraryCatalog::default(),
        // Каталог со материалами под клипы набора.
        FixtureId::ClipsWithGaps => catalogs::clips_with_gaps_library(),
        // Каталог с шестью короткими заготовками.
        FixtureId::ShortClips => catalogs::short_clips_library(),
        // Каталог с видео, звуком и текстом.
        FixtureId::MixedMedia => catalogs::mixed_media_library(),
        // Каталог вертикального проекта: ролик и подложка.
        FixtureId::Vertical => catalogs::vertical_library(),
    }
}

// Тесты наборов: проверяем назначение каждого сценария и разбор аргументов.
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    // Импортируем всё из родительского модуля наборов.
    use super::*;
    // Импортируем тип вкладки библиотеки для проверок каталога.
    use crate::model::library::LibraryTab;
    // Импортируем тип дорожки для проверки состава смешанного набора.
    use crate::model::project::TrackKind;

    // Загружаем набор и разбираем его на документ и каталог — так же, как это делает приложение.
    fn load(id: FixtureId) -> (Project, LibraryCatalog) {
        // Набор отдаёт владение обеими частями; снаружи доступен только этот путь.
        Fixture::load(id).into_parts()
    }

    // Проверяем, что каждый сценарий грузится и отвечает своему назначению.
    #[test]
    // Тест содержимого наборов.
    fn every_fixture_matches_its_purpose() {
        // Пустой проект не должен нести ни дорожек, ни карточек.
        let (empty, empty_cards) = load(FixtureId::EmptyProject);
        assert!(empty.tracks().is_empty());
        assert!(empty_cards.for_tab(LibraryTab::Media).is_empty());
        // Набор с пробелами обязан иметь паузы между клипами.
        let (gaps, _) = load(FixtureId::ClipsWithGaps);
        let video = &gaps.tracks()[1];
        assert!(video.clips()[1].start() > video.clips()[0].end());
        // Короткие клипы должны быть короче секунды и стоять вплотную.
        let (short, _) = load(FixtureId::ShortClips);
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
        let (mixed, mixed_cards) = load(FixtureId::MixedMedia);
        let kinds: Vec<TrackKind> = mixed.tracks().iter().map(|t| t.kind()).collect();
        assert!(kinds.contains(&TrackKind::Video));
        assert!(kinds.contains(&TrackKind::Audio));
        assert!(kinds.contains(&TrackKind::Text));
        // Каталог смешанного набора обязан отдавать карточки по трём видам.
        assert!(!mixed_cards.for_tab(LibraryTab::Media).is_empty());
        assert!(!mixed_cards.for_tab(LibraryTab::Audio).is_empty());
        assert!(!mixed_cards.for_tab(LibraryTab::Text).is_empty());
        // Эталонный набор обязан сохранять текущий вид приложения.
        let (demo, demo_cards) = load(FixtureId::Demo);
        assert_eq!(demo.tracks().len(), 4);
        assert_eq!(demo.clip_count(), 2);
        assert!(!demo_cards.for_tab(LibraryTab::Media).is_empty());
    }

    // Проверяем, что вертикальный набор действительно вертикальный.
    #[test]
    // Тест вертикального проекта.
    fn vertical_fixture_is_vertical() {
        // Загружаем вертикальный набор.
        let (vertical, vertical_cards) = load(FixtureId::Vertical);
        // Берём настройки проекта из документа.
        let size = vertical.settings().frame_size();
        // Утверждаем высоту кадра больше ширины.
        assert!(size.height() > size.width());
        // Утверждаем честную подпись настроек из данных документа.
        assert_eq!(vertical.settings().label(), "1080×1920 30fps");
        // Утверждаем, что в документе есть содержимое на всех дорожках.
        assert!(vertical.content_duration().as_secs_f64() > 0.0);
        // Каталог вертикального набора показывает свой ролик.
        assert!(!vertical_cards.for_tab(LibraryTab::Media).is_empty());
    }

    // Проверяем, что длительность последовательности считается по содержимому, а не хранится.
    #[test]
    // Тест длительности проектов наборов.
    fn fixture_durations_come_from_content() {
        // Эталонный набор длится столько, сколько его ролик.
        let (demo, _) = load(FixtureId::Demo);
        assert!((demo.content_duration().as_secs_f64() - 184.0).abs() < 1e-9);
        // Набор с пробелами длится до конца третьего клипа.
        let (gaps, _) = load(FixtureId::ClipsWithGaps);
        assert!((gaps.content_duration().as_secs_f64() - 15.0).abs() < 1e-9);
        // Пустой набор не имеет длительности содержимого.
        let (empty, _) = load(FixtureId::EmptyProject);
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
