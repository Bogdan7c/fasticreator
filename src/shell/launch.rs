//! Ключи запуска: что открыть и какого размера показать окно.
//!
//! Разбирает их оболочка, потому что размер окна — её дело. Редактор получает только [`StartRequest`], а
//! документ о ключах не знает вовсе.
use crate::{app::StartRequest, model::fixtures::FixtureId};
use egui::Vec2;
use std::path::PathBuf;

/// Что просит запуск окна: с чего начать редактору и какого размера окно открыть.
///
/// Ключи условий — механизм разработки и проверок, а не настройка пользователя.
#[derive(Debug, Clone, PartialEq)]
pub struct RunRequest {
    /// С чего начинает редактор: документ и место настроек.
    pub start: StartRequest,
    /// Размер окна в точках: нужен, чтобы снять окно при заданном размере.
    pub window_size: Option<Vec2>,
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
        "Fasticreator\nUsage: fasticreator [<project file>] [--fixture <name>] [--window <WxH>] [--workspace <file>]\n\
         \x20      fasticreator --serve [<project file>]   without a window, for other programs (--serve --help)\n\
         \x20      fasticreator --connectors               who may connect (--connectors --help)\n\
         \x20      fasticreator --check-report <folder>    is a saved report whole and what it can tell\n\
         \x20      fasticreator --list-fixtures\n\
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
        start: StartRequest {
            // Набор данных: ключ разработчика или набор по умолчанию.
            fixture: requested,
            // Путь настроек компоновки, если его назвали.
            workspace_path,
            project_path,
        },
        // Размер окна, если его назвали.
        window_size,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_argument_is_the_project_to_open() {
        let parse = |args: &[&str]| {
            parse_args(&args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>())
        };
        let Ok(CliRequest::Run(run)) =
            parse(&["/tmp/film.fcreator", "--workspace", "/tmp/ws.toml"])
        else {
            panic!("project path must be accepted");
        };
        assert_eq!(
            run.start.project_path,
            Some(PathBuf::from("/tmp/film.fcreator"))
        );
        assert_eq!(
            run.start.workspace_path,
            Some(PathBuf::from("/tmp/ws.toml"))
        );
        assert!(
            parse(&["a.fcreator", "b.fcreator"]).is_err(),
            "one window — one project"
        );
        assert!(parse(&["--film.fcreator"]).is_err());
    }

    // Проверяем, что выбор набора в командной строке не угадывается, а проверяется.
    #[test]
    // Тест разбора аргументов запуска.
    fn cli_selects_fixture_by_exact_token() {
        // Собираем запрос запуска из ответа разбора: проверяем только выбранный набор.
        let fixture_of = |args: &[&str]| run_request(args).start.fixture;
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
            workspace.start.workspace_path,
            Some(std::path::PathBuf::from("/tmp/check.toml"))
        );
        // Ключи можно совмещать с выбором набора.
        let all = run_request(&[
            "--fixture=vertical",
            "--window=800x427",
            "--workspace=/tmp/w.toml",
        ]);
        // Сверяем набор данных.
        assert_eq!(all.start.fixture, Some(FixtureId::Vertical));
        // Сверяем размер окна.
        assert_eq!(all.window_size, Some(Vec2::new(800.0, 427.0)));
        // Сверяем путь настроек.
        assert_eq!(
            all.start.workspace_path,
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
