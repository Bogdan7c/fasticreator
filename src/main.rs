//! Точка входа Fasticut: создаём окно и запускаем редактор.
//! Ввод и запуск здесь, вся логика живёт в модуле app.

// Декларируем модуль приложения с панелями.
mod app;
mod shell;
// Декларируем безопасную замену файла: ею пользуются файл проекта и настройки компоновки.
mod atomic_file;
// Декларируем модуль конфига темы и размеров.
mod config;
// Декларируем единую точку монтажных изменений: команды и владельца документа.
mod editor;
// Контракт export simulation: параметры, capabilities и снимки фоновых задач.
mod export;
// Декларируем доменную модель проекта.
mod model;
// Независимые owned контракты непрерывного воспроизведения.
mod playback;
// Декларируем библиотеку медиа: вкладки, правила списка и очередь импорта.
mod library;
// Декларируем файл проекта: версионированное описание документа, чтение и запись.
mod project_file;
// Декларируем границу медиасервисов: контракт запросов, мок и службу очереди.
// Контракт подготовлен целиком, а его потребители приходят шагами 12–20: библиотека и превью
// начнут подавать запросы на шагах 12 и 13. До этого часть контракта не вызывается в сборке
// без тестов, поэтому метка стоит до подключения первого настоящего потребителя.
#[cfg_attr(not(test), allow(dead_code))]
mod media;
// Декларируем состояние интерфейса.
mod state;
// Декларируем геометрию таймлайна: перевод время↔пиксели, деления линейки, области панели.
mod timeline;
// Декларируем общие средства тестов: они собираются только для cargo test.
#[cfg(test)]
mod test_support;
// Декларируем шесть зон интерфейса.
mod ui;
// Декларируем настройки рабочего пространства: размеры и видимость панелей, масштаб интерфейса.
mod workspace;
// Декларируем переиспользуемые виджеты.
mod widgets;

// Импортируем опции нативного окна eframe.
use eframe::NativeOptions;
// Импортируем конфиг по умолчанию.
use config::AppConfig;
// Импортируем структуру приложения.
use app::EditorApp;
// Импортируем разбор аргументов, запрос запуска и текст справки.
use model::fixtures::{CliRequest, parse_args, usage};

// Запускаем нативное окно редактора.
fn main() -> anyhow::Result<()> {
    // Собираем аргументы запуска без имени программы.
    let args: Vec<String> = std::env::args().skip(1).collect();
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
            return Ok(());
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
    // Оба host используют единственный источник startup geometry/config.
    let shell_settings = shell::WindowSettings::from_request(&config, &run);
    let host = shell::HostKind::from_environment()?;
    let minimum = shell_settings.minimum_size;
    let start_size = shell_settings.start_size;
    // Копируем название приложения для заголовка окна.
    let title = shell_settings.title.clone();
    // Собираем опции нативного окна.
    let options = NativeOptions {
        // Задаём стартовый размер, совпадающий с предоставленным референсом.
        viewport: egui::ViewportBuilder::default()
            // Устанавливаем заголовок окна без чужой марки.
            .with_title(title)
            // Убираем системную рамку, которой нет на целевом макете.
            .with_decorations(false)
            // Устанавливаем стартовый размер окна из запроса запуска.
            .with_inner_size(start_size)
            // Устанавливаем минимальный размер из конфига.
            .with_min_inner_size(minimum),
        // Оставляем остальные опции по умолчанию.
        ..Default::default()
    };
    // Собираем приложение до окна: набор данных и место настроек уже выбраны аргументами.
    let app = EditorApp::start(config, run);
    if host == shell::HostKind::Native {
        return shell::run(app, shell_settings);
    }
    // Запускаем цикл eframe с готовым приложением.
    eframe::run_native(
        // Передаём название приложения для идентификации.
        "Fasticut",
        // Передаём собранные опции окна.
        options,
        // Передаём фабрику, которая отдаёт уже собранное приложение.
        Box::new(move |_cc| Ok(Box::new(app))),
    )
    .map_err(|error| anyhow::anyhow!("Legacy eframe host: {error}"))
}
