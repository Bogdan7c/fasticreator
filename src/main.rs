//! Точка входа Fasticreator: создаём окно и запускаем редактор.
//! Ввод и запуск здесь, вся логика живёт в модуле app.

// Декларируем модуль приложения с панелями.
mod app;
/// Память редактора о своих последних минутах.
mod black_box;
mod shell;
// Субтитры из речи: деление на подписи и запись SRT.
mod captions;
// Декларируем работу впрок в отдельном процессе: края кадров, подготовку к экспорту.
mod cache_making;
// Декларируем модуль конфига темы и размеров.
mod config;
// Библиотека эффектов: встроенные и папка пользователя.
mod curve_shelf;
/// Рисунки из файлов SVG.
mod drawings;
mod effect_library;
mod effect_presets;
/// Таблица цвета из файла.
mod lut_file;
// Показ папки средствами рабочего стола.
mod desktop;
// Декларируем пробу незнакомых эффектов в отдельном процессе.
mod effect_trial;
// Экспорт в видеофайл: очередь задач и отдельный процесс, который кодирует.
mod export;
mod file_watch;
// Декларируем мост к медиадвижку: таймлайн, проигрыватель, разбор файлов.
mod engine;
/// Язык, которым помощники рассказывают о работе.
mod helper_channel;
// Декларируем кадры движка внутри интерфейса без копирования.
mod gpu_textures;
// Рисование интерфейса видеокартой.
mod painter;
// Декларируем библиотеку медиа: вкладки, правила списка и очередь импорта.
/// Личности проектов.
mod identity;
mod library;
mod personal_file;
/// Личные папки программы и переезд с прежнего имени.
mod personal_home;
/// Настройки инструментов без раскладки окна.
mod preferences;
/// Слова к причинам отказа: одни и те же в окне и без него.
mod refusal_words;
// Сборка сцены сценарием без окна.
mod scene;
// Декларируем границу медиасервисов: контракт запросов, мок и службу очереди.
mod media;
/// Просьбы и события файла проекта.
mod saving;
/// Редактор без окна: дверь для чужих программ и их список.
mod serve;
/// «Сбалансировать звук»: расчёт в своём потоке.
mod sound_balance;
/// Речь монтажа: слова на своих местах и паузы между ними.
mod spoken;
// Сессия ядра: документ и его клиенты.
mod session;
// Декларируем состояние интерфейса.
mod state;
// Декларируем геометрию таймлайна: перевод время↔пиксели, деления линейки, области панели.
mod timeline;
// Цвета интерфейса: роли и две палитры.
mod theme;
// Сохранённые стили титров и шрифты из файлов.
mod font_shelf;
mod template_shelf;
mod title_styles;
// Декларируем общие средства тестов: они собираются только для cargo test.
#[cfg(test)]
mod test_support;
// Декларируем шесть зон интерфейса.
mod ui;
// Декларируем настройки рабочего пространства: размеры и видимость панелей, масштаб интерфейса.
mod workspace;
// Декларируем переиспользуемые виджеты.
mod widgets;

// Документ живёт своим крейтом, а зовут его части по-прежнему `crate::model::…`.
use document::{atomic_file, editor, model, project_file};
// Импортируем конфиг по умолчанию.
use config::AppConfig;
// Импортируем структуру приложения.
use app::EditorApp;
// Импортируем разбор аргументов, запрос запуска и текст справки.
use shell::{CliRequest, parse_args, usage};

// Запускаем нативное окно редактора или, по особому ключу, экспорт без окна.
fn main() -> anyhow::Result<std::process::ExitCode> {
    // Собираем аргументы запуска без имени программы.
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Раньше всех: дальше эти папки открывают и окно, и помощники.
    personal_home::adopt_former_folders();
    // И окну, и экспорту нужны одни и те же шрифты.
    font_shelf::FontShelf::system().connect();
    // Этот ключ передаёт только сам редактор: человеку он не нужен, поэтому в справке его нет.
    if args.first().is_some_and(|flag| flag == export::HELPER_FLAG) {
        use_cache_of_window();
        return Ok(export::run_helper(&app::black_box_settings(
            &AppConfig::default(),
            None,
        )));
    }
    // Так же, без окна, пробуют незнакомый эффект.
    if args
        .first()
        .is_some_and(|flag| flag == effect_trial::HELPER_FLAG)
    {
        use_cache_of_window();
        return Ok(effect_trial::run_helper());
    }
    // Собрать проект по сценарию: проба для будущего агента.
    if let Some((flag, rest)) = args.split_first()
        && flag == scene::HELPER_FLAG
    {
        use_cache_of_window();
        return Ok(scene::run_helper(rest, usual_of_scenes()));
    }
    if let Some((flag, rest)) = args.split_first() {
        if flag == serve::FLAG {
            return serve::run(rest);
        }
        if flag == serve::CONNECTORS_FLAG {
            return serve::manage_connectors(rest);
        }
    }
    // И так же считают впрок то, чему нужен свежий процесс.
    if args
        .first()
        .is_some_and(|flag| flag == cache_making::HELPER_FLAG)
    {
        use_cache_of_window();
        return Ok(cache_making::run_helper());
    }
    // Разбираем аргументы до открытия окна: неизвестный флаг не должен открывать окно молча.
    let request = match parse_args(&args) {
        // Аргументы понятны: продолжаем запуск.
        Ok(request) => request,
        // Непонятный ввод: печатаем причину и выходим с кодом ошибки.
        Err(message) => {
            // Печатаем сообщение вместе со справкой по наборам.
            eprintln!("{message}");
            // Завершаем процесс до создания окна.
            std::process::exit(2);
        }
    };
    // Разбираем запрос командной строки: справка завершает запуск без окна.
    let run = match request {
        // Справку по наборам печатаем без запуска окна.
        CliRequest::ShowFixtures => {
            // Выводим список наборов и правила запуска.
            print!("{}", usage());
            // Завершаем запуск успешно: окно для справки не нужно.
            return Ok(std::process::ExitCode::SUCCESS);
        }
        // Разработчик просит окно: набор и условия показа приходят в запросе.
        CliRequest::Run(run) => run,
    };
    // Собираем конфиг по умолчанию без хардкода в коде запуска.
    let config = AppConfig::default();
    // Считаем стартовую компоновку для самого тесного случая — минимального окна.
    let startup_plan = workspace::PanelPlan::for_window(
        // Минимальное окно: самый тесный случай, который обязан работать.
        config.layout.min_window_size,
        // Геометрия окна.
        &config.layout,
        // Стартовые размеры панелей из настроек рабочего пространства.
        workspace::WorkspaceSettings::from_layout(&config.layout).requested_panels(),
        // Стартовая компоновка показывает все панели.
        workspace::PanelVisibility::default(),
    );
    // Проверяем в debug-сборке, что стартовая компоновка оставляет центру читаемое место.
    debug_assert!(
        // Ширина центра не меньше целевой: превью должно читаться.
        startup_plan.center.x >= config::LayoutConfig::TARGET_CENTER_WIDTH
            // Высота центра не меньше жёсткого минимума: кадр не должен превратиться в полоску.
            && startup_plan.center.y >= config.layout.min_center_height,
        // Сообщаем о битой стартовой компоновке.
        "Default layout does not keep the center readable in the minimum window",
    );
    shell::validate_host_environment()?;
    // Журнал заводится раньше движка и видеокарты: всё, что случится при их запуске, уже записано.
    let black_box = app::start_black_box(&config, run.start.workspace_path.as_deref());
    let shell_settings = shell::WindowSettings::from_request(&config, &run)?;
    // Список системных шрифтов собирается заранее: первый титр не задержит кадр.
    std::thread::Builder::new()
        .name("fonts".to_owned())
        .spawn(|| lettering::Fonts::shared().families())?;
    // Единственный native host получает готовые настройки и владельцев редактора.
    shell::run(
        move |gpu| EditorApp::start(config, run.start, gpu, black_box),
        shell_settings,
    )?;
    Ok(std::process::ExitCode::SUCCESS)
}

/// Кеш у помощника тот же, что у окна, которое его запустило.
fn use_cache_of_window() {
    engine::cache_folder::inherit_cache_home(personal_home::usual_cache());
}

/// Обычные значения сценария: те же, что у клипов и рисунков, поставленных руками.
fn usual_of_scenes() -> scene::Usual {
    scene::Usual {
        length: library::DEFAULT_TEXT_DURATION,
        drawings: preferences::DrawingSettings::default(),
    }
}
