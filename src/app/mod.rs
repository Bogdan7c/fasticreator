//! Владелец интерфейса: собирает панели и хранит состояние.

use eframe::egui::{
    Color32, CornerRadius, Key, Margin, Modifiers, Shadow, Stroke, Theme, ViewportCommand, Visuals,
};

use crate::backend::{EditorBackend, StubBackend};
use crate::config::AppConfig;
// Импортируем владельца документа, действия интерфейса и итоги истории правок:
// интерфейс меняет проект только ими.
use crate::editor::{
    DocumentChange, DocumentOrigin, EditorAction, EditorController, GestureOutcome, HistoryOutcome,
};
// Импортируем контракт медиасервисов: службу очереди, события, часы и управляемый мок.
use crate::media::{
    DocumentStamp, MediaClock, MediaEvent, MediaService, MockMediaProvider, MockScenario,
};
use crate::model::fixtures::{Fixture, RunRequest};
// Импортируем модель проекта: она приходит при замене документа целиком.
use crate::model::project::Project;
use crate::state::UiState;
// Импортируем надписи: панели получают тексты отсюда, а не сочиняют их сами.
use crate::ui::{notices, timeline, top_bar};
// Импортируем доступность контролов: кнопки истории гаснут, когда отменять нечего.
use crate::widgets::control::Availability;
// Импортируем владельца настроек рабочего пространства: компоновка окна принадлежит ему.
use crate::workspace::{Workspace, WorkspaceStore};

// Подмодуль адаптера представления: он владеет текстурами кадров, а не контракт.
mod presentation;
// Импортируем адаптер представления кадров.
use presentation::FramePresentation;
// Подмодуль выбора файла проекта: системный диалог и подставной выбор в тестах.
mod picker;
// Подмодуль потока работы с файлом: путь, запись, чтение и вопросы пользователю.
// Модуль открыт внутри crate: надписи интерфейса объясняют события этого потока.
pub(crate) mod save_flow;
// Подмодуль фоновой записи файла проекта.
mod save_worker;
// Подмодуль компоновки окна: панели собираются по плану настроек рабочего пространства.
mod layout;

// Импортируем системный выбор файла: им пользуется приложение по умолчанию.
use picker::SystemFilePicker;
// Импортируем поток работы с файлом и его события.
use save_flow::{SaveEvent, SaveFlow, UnsavedChoice};
// Импортируем кодирование файла проекта: запись идёт через исполнителя.
use crate::project_file::AtomicProjectWriter;
// Импортируем меню файла и подтверждение потери правок.
use crate::ui::{confirm, file_menu::FileMenuChoice};
// Импортируем ответ пользователя в подтверждении.
use confirm::UnsavedAnswer;

// Прозрачность ползунка прокрутки в покое: он виден, но не спорит с содержимым панели.
const DORMANT_SCROLL_OPACITY: f32 = 0.35;

pub struct EditorApp {
    config: AppConfig,
    state: UiState,
    // Единственный владелец документа монтажа: панели получают его только на чтение.
    controller: EditorController,
    // Начинка движка: сейчас отдаёт каталог библиотеки, позже — медиасервисы.
    backend: Box<dyn EditorBackend>,
    // Медиасервисы: очередь запросов, их актуальность и ограничение очереди.
    media: MediaService,
    // Адаптер представления: кадры сервиса становятся текстурами egui.
    frames: FramePresentation,
    // Буфер событий кадра: переиспользуется, чтобы не выделять память на каждый кадр.
    media_events: Vec<MediaEvent>,
    // Последние известные часы кадра: по ним медиасервис планирует сроки ответов.
    media_clock: MediaClock,
    // Поток работы с файлом проекта: путь, фоновая запись, autosave и вопросы пользователю.
    save: SaveFlow,
    // Буфер событий файла кадра: переиспользуется, чтобы не выделять память на каждый кадр.
    save_events: Vec<SaveEvent>,
    // Настройки рабочего пространства: размеры и видимость панелей, масштаб интерфейса.
    workspace: Workspace,
    // Применена ли тема к контексту: стиль ставится один раз, а не каждый кадр.
    theme_ready: bool,
}

impl EditorApp {
    // Собираем приложение по запросу запуска: набор данных и место настроек компоновки.
    // Ключи запуска — механизм разработки: ими снимают окно при заданном размере,
    // и тогда файл настроек указывают отдельно, чтобы не менять настройки пользователя.
    pub fn start(config: AppConfig, run: RunRequest) -> Self {
        // Набор данных: явный ключ разработчика или набор по умолчанию.
        let fixture = match run.fixture {
            // Разработчик назвал набор.
            Some(id) => Fixture::load(id),
            // Ключа не было: открывается набор по умолчанию.
            None => Fixture::default_fixture(),
        };
        // Место настроек компоновки: заданный файл или системный каталог настроек.
        let store = match run.workspace_path {
            // Разработчик указал файл настроек: приложение работает с ним.
            Some(path) => WorkspaceStore::at(path),
            // Пути нет: компоновка живёт в системном каталоге настроек.
            None => WorkspaceStore::from_system(),
        };
        // Разбираем набор: документ уходит контроллеру, каталог — бэкенду библиотеки.
        let (document, library) = fixture.into_parts();
        // Собираем приложение из выбранного документа и места настроек.
        Self::build(config, document, library, store)
    }

    // Создаём приложение для тестов: набор по умолчанию и компоновка только в памяти.
    // Тесты не должны читать и менять настройки рабочего пространства живого пользователя.
    #[cfg(test)]
    pub fn for_tests(config: AppConfig) -> Self {
        // Разбираем набор по умолчанию на документ и каталог библиотеки.
        let (document, library) = Fixture::default_fixture().into_parts();
        // Собираем приложение с набором по умолчанию и местом настроек без файла.
        Self::build(
            config,
            document,
            library,
            WorkspaceStore::without_location(),
        )
    }

    // Создаём приложение для тестов с выбранным набором данных.
    #[cfg(test)]
    pub fn for_tests_with_fixture(config: AppConfig, fixture: Fixture) -> Self {
        // Разбираем набор теста на документ и каталог библиотеки.
        let (document, library) = fixture.into_parts();
        // Собираем приложение с набором теста и местом настроек без файла.
        Self::build(
            config,
            document,
            library,
            WorkspaceStore::without_location(),
        )
    }

    // Создаём приложение для тестов из готового документа.
    //
    // Нужно там, где сценарий требует своего документа: наборы данных описывают эталонный вид,
    // а проверка жеста — конкретные времена, скорости и пробелы между клипами.
    #[cfg(test)]
    pub fn for_tests_with_project(config: AppConfig, document: Project) -> Self {
        // Каталог библиотеки пуст: такой тест проверяет документ, а не карточки.
        Self::build(
            config,
            document,
            crate::model::library::LibraryCatalog::default(),
            WorkspaceStore::without_location(),
        )
    }

    // Собираем приложение из конфига, документа, каталога библиотеки и места настроек окна.
    fn build(
        config: AppConfig,
        document: Project,
        library: crate::model::library::LibraryCatalog,
        store: WorkspaceStore,
    ) -> Self {
        // Копируем имя проекта из конфига в начальное состояние.
        let name = config.copy.project_name.clone();
        // Читаем настройки рабочего пространства до сборки интерфейса: панели строятся по ним.
        let workspace = Workspace::load(store, &config.layout);
        // Собираем приложение из конфига, состояния, контроллера и начинки.
        Self {
            // Конфиг темы, геометрии и подписей.
            config,
            // Начальное состояние интерфейса.
            state: UiState::with_project_name(name),
            // Документ монтажа вместе с ревизией живёт у контроллера.
            controller: EditorController::new(document),
            // Начинка отдаёт каталог библиотеки набора данных.
            backend: Box::new(StubBackend::from_library(library)),
            // Медиасервисы сегодня обслуживает управляемый мок: настоящего декодирования нет.
            media: MediaService::new(Box::new(MockMediaProvider::new(MockScenario::default()))),
            // Кадра пока нет: адаптер представления пуст.
            frames: FramePresentation::new(),
            // Буфер событий кадра пока пуст.
            media_events: Vec::new(),
            // До первого кадра окна часы стоят в начале отсчёта.
            media_clock: MediaClock::ZERO,
            // Файл проекта пишется настоящей атомарной записью, а путь выбирает системный диалог.
            save: SaveFlow::new(
                Box::new(AtomicProjectWriter::new()),
                Box::new(SystemFilePicker),
            ),
            // Буфер событий файла пока пуст.
            save_events: Vec::new(),
            // Настройки рабочего пространства прочитаны из файла.
            workspace,
            // Тема ещё не отдана контексту: это случится в первом кадре.
            theme_ready: false,
        }
    }
    // Открываем другой проект: документ, история и медиасессия начинаются заново.
    // Документ заменяется только целиком: частично разобранный файл документом не становится.
    pub fn replace_document(
        &mut self,
        // Документ, который становится живым.
        document: Project,
        // Откуда документ пришёл: у нового проекта файла нет.
        origin: DocumentOrigin,
    ) {
        // Документ, история и контрольная точка заменяются владельцем документа.
        self.controller.replace_document(document, origin);
        // Расчёты прежнего проекта к новому не относятся: очередь начинается с нового поколения.
        // Часы берём последние известные: по ним исполнитель назначит подтверждения отмены.
        self.media.begin_session(self.media_clock);
        // Показанный кадр относился к прежнему проекту и переживать его не должен.
        self.frames.clear();
        // Выделение прежнего документа не переживает замену: номера клипов чужого проекта не наши.
        self.state.clear_selection();
        // Незавершённый жест таймлайна тоже не переживает замену: его стартовые значения чужие.
        self.state.timeline.cancel_interaction();
        // Перетаскивание маркера и поле имени тоже относятся к прежнему документу.
        self.state.marker.cancel_interaction();
    }

    // Подставляем свой поток работы с файлом: тесты не открывают системных диалогов.
    #[cfg(test)]
    pub fn attach_save_flow(&mut self, flow: SaveFlow) {
        // Заменяем поток целиком: выбор файла и исполнитель записи приходят из теста.
        self.save = flow;
    }

    // Отдаём поток работы с файлом: тесты проверяют его состояние и вопросы пользователю.
    #[cfg(test)]
    pub fn save_flow(&self) -> &SaveFlow {
        // Возвращаем поток без изменяемого доступа.
        &self.save
    }

    #[allow(dead_code)]
    pub fn attach_backend(&mut self, new: Box<dyn EditorBackend>) {
        self.backend = new;
    }
    // Отдаём документ для проверок кадра: в самом приложении чтение идёт через контроллер.
    #[cfg(test)]
    pub fn document(&self) -> &crate::model::project::Project {
        // Возвращаем документ владельца без изменяемого доступа.
        self.controller.document()
    }

    // Отдаём настройки рабочего пространства: тесты сверяют размеры, видимость и масштаб.
    #[cfg(test)]
    pub fn workspace(&self) -> &Workspace {
        // Возвращаем владельца настроек без изменяемого доступа.
        &self.workspace
    }

    // Отдаём настройки рабочего пространства изменяемыми: тесты ставят место файла и правки.
    #[cfg(test)]
    pub fn workspace_mut(&mut self) -> &mut Workspace {
        // Возвращаем владельца настроек с правом правки.
        &mut self.workspace
    }
    // Отдаём контексту тему и шаг раскладки один раз, а не каждый кадр.
    // Стиль egui живёт в опциях контекста: там же его берут всплывающие меню и подсказки,
    // поэтому переустановка темы на каждом кадре ничего не добавляла, кроме работы.
    fn ensure_theme(&mut self, context: &eframe::egui::Context) {
        // Тема уже отдана контексту: повторять нечего.
        if self.theme_ready {
            // Выходим, не трогая стиль.
            return;
        }
        // Собираем тёмное оформление проекта.
        let visuals = self.dark_visuals();
        // Ставим его обеим темам: смена системной темы не должна снимать оформление проекта.
        context.style_mut_of(Theme::Dark, |style| style.visuals = visuals.clone());
        // Вторая тема получает то же оформление.
        context.style_mut_of(Theme::Light, |style| style.visuals = visuals);
        // Шаг раскладки и отступы тоже живут в стиле контекста.
        context.all_styles_mut(|style| {
            // Расстояние между элементами панелей.
            style.spacing.item_spacing = eframe::egui::vec2(6.0, 4.0);
            // Внутренние отступы кнопок.
            style.spacing.button_padding = eframe::egui::vec2(8.0, 4.0);
            // Окна без внешних полей: рамка рисуется своей темой.
            style.spacing.window_margin = Margin::ZERO;
            // Небольшой отступ всплывающих меню.
            style.spacing.menu_margin = Margin::same(4);
            // Ползунок прокрутки виден и без наведения: иначе о прокрутке никто не догадается.
            // Место под полосу не меняется: это стиль только ползунка.
            style.spacing.scroll.dormant_handle_opacity = DORMANT_SCROLL_OPACITY;
        });
        // Отмечаем, что тема применена.
        self.theme_ready = true;
    }

    // Собираем тёмное оформление проекта: цвета приходят из конфига темы.
    fn dark_visuals(&self) -> Visuals {
        let mut visuals = Visuals::dark();
        visuals.panel_fill = self.config.theme.panel_bg;
        visuals.window_fill = self.config.theme.panel_bg;
        visuals.extreme_bg_color = self.config.theme.window_bg;
        visuals.faint_bg_color = Color32::from_rgb(32, 32, 36);
        visuals.override_text_color = Some(self.config.theme.text_primary);
        visuals.hyperlink_color = self.config.theme.accent;
        visuals.selection.bg_fill = Color32::from_rgb(0, 90, 92);
        visuals.selection.stroke = Stroke::new(1.0, self.config.theme.accent);
        visuals.window_shadow = Shadow::NONE;
        visuals.popup_shadow = Shadow::NONE;
        visuals.window_stroke = Stroke::NONE;
        visuals.window_corner_radius = CornerRadius::ZERO;
        visuals.widgets.noninteractive.bg_fill = self.config.theme.panel_bg;
        visuals.widgets.noninteractive.weak_bg_fill = self.config.theme.panel_bg;
        visuals.widgets.noninteractive.bg_stroke = Stroke::NONE;
        visuals.widgets.noninteractive.fg_stroke =
            Stroke::new(1.0, self.config.theme.text_secondary);
        visuals.widgets.noninteractive.corner_radius = CornerRadius::same(4);
        visuals.widgets.inactive.bg_fill = Color32::from_rgb(40, 40, 44);
        visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(40, 40, 44);
        visuals.widgets.inactive.bg_stroke = Stroke::NONE;
        visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, self.config.theme.text_primary);
        visuals.widgets.inactive.corner_radius = CornerRadius::same(4);
        visuals.widgets.hovered.bg_fill = Color32::from_rgb(52, 52, 56);
        visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(52, 52, 56);
        visuals.widgets.hovered.bg_stroke = Stroke::NONE;
        visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, Color32::WHITE);
        visuals.widgets.hovered.corner_radius = CornerRadius::same(4);
        visuals.widgets.active.bg_fill = Color32::from_rgb(60, 60, 64);
        visuals.widgets.active.weak_bg_fill = Color32::from_rgb(60, 60, 64);
        visuals.widgets.active.bg_stroke = Stroke::NONE;
        visuals.widgets.active.corner_radius = CornerRadius::same(4);
        visuals.slider_trailing_fill = true;
        // Отдаём готовое оформление вызывающему коду: применяет его ensure_theme.
        visuals
    }
}

// Реализация кадра eframe: отдаём кадр общей сборке панелей.
impl eframe::App for EditorApp {
    fn ui(&mut self, ui: &mut eframe::egui::Ui, _frame: &mut eframe::Frame) {
        // Вся отрисовка живёт в compose: её же вызывает headless-тест полного кадра.
        self.compose(ui);
    }
}

// Сборка полного кадра интерфейса из панелей.
impl EditorApp {
    // Рисуем кадр в переданный корневой Ui: окно и тест идут одним путём.
    fn compose(&mut self, ui: &mut eframe::egui::Ui) {
        // Отдаём контексту тему и шаг раскладки: повторять их каждый кадр незачем.
        self.ensure_theme(ui.ctx());
        // Отдаём egui масштаб интерфейса: он же согласует минимальный размер окна.
        self.workspace.apply_scale(ui.ctx(), &self.config.layout);
        // Прокачиваем медиасервис до панелей: свежий кадр этого кадра смогут нарисовать (шаг 13).
        self.pump_media(ui);
        // Применяем ответы фоновой записи до панелей: подпись сохранения уже свежая.
        self.pump_save();
        // Причину отказа настроек компоновки показываем словами, а не прячем.
        if let Some(error) = self.workspace.take_new_complaint() {
            // Тексты живут в notices: владелец настроек их не сочиняет.
            self.state.notify(notices::workspace_complaint(&error));
        }
        // Читаем ввод жеста до отрисовки панелей: Escape отменяет жест, начатый раньше.
        self.follow_gesture_input(ui);
        // Время кадра нужно часам воспроизведения, автосохранению и записи настроек.
        let frame_time = ui.input(|input| input.time);
        // Длительность последовательности считается по содержимому всех дорожек документа.
        let duration = self.controller.document().content_duration();
        // Воспроизведение двигается по часам кадра.
        if self.state.tick_playback(frame_time, duration) {
            // Просим следующий кадр: без этого воспроизведение остановилось бы.
            ui.ctx().request_repaint();
        }
        // Собираем панели по плану компоновки: их размеры и видимость задаёт пользователь.
        layout::show_panels(self, ui);
        // Поверх панелей показываем вопрос о несохранённых правках, если он есть.
        self.show_unsaved_question(ui);
        // После панелей закрываем жест, который никто не подтвердил: объект мог исчезнуть из кадра.
        self.close_orphan_gesture(ui);
        // Автоматическое сохранение срабатывает по часам кадра, но пишет настоящий файл.
        self.save
            .tick_autosave(frame_time, &mut self.controller, &mut self.save_events);
        // Запись могла начаться прямо сейчас: применяем её последствия в этом же кадре.
        self.flush_save_events();
        // Настройки компоновки уходят на диск, когда правки устоялись.
        self.workspace.tick(frame_time);
        // Просьба закрыть окно приходит и от системы, и от кнопки шапки.
        if ui.ctx().input(|input| input.viewport().close_requested()) {
            // При несохранённых правках закрытие сначала требует ответа пользователя.
            self.save.request_close(&mut self.controller);
            // Отменяем закрытие: приложение само решит, когда закрывать окно.
            ui.ctx().send_viewport_cmd(ViewportCommand::CancelClose);
        }
        // Разрешение закрыть окно выдаёт поток файла: без правок или после ответа пользователя.
        if self.save.take_close_approval() {
            // Компоновку записываем перед закрытием: ждать задержку некому.
            self.workspace.flush();
            // Закрываем окно только по этому разрешению.
            ui.ctx().send_viewport_cmd(ViewportCommand::Close);
        }
    }

    // Исполняем действия шапки: меню файла, меню компоновки и кнопки окна.
    fn apply_top_bar_actions(
        &mut self,
        // Действия, собранные шапкой за кадр.
        actions: Vec<top_bar::TopBarAction>,
        // Контекст окна: им выполняются команды окна и читается его состояние.
        context: &eframe::egui::Context,
    ) {
        // Действия идут в порядке, в котором их собрала шапка.
        for action in actions {
            // Разбираем вид действия.
            match action {
                // Пункт меню File: интервал автосохранения отсчитывается от часов кадра.
                top_bar::TopBarAction::File(choice) => {
                    // Часы берём у контекста: шапка их не передаёт.
                    let frame_time = context.input(|input| input.time);
                    // Исполняем выбранный пункт меню.
                    self.apply_file_choice(choice, frame_time);
                }
                // Действие меню компоновки: панели, масштаб интерфейса и возврат компоновки.
                top_bar::TopBarAction::Layout(action) => {
                    // Компоновка меняется только владельцем настроек рабочего пространства.
                    self.workspace.apply(action, context, &self.config.layout);
                }
                // Просьба закрыть окно: несохранённые правки сначала требуют ответа.
                top_bar::TopBarAction::RequestClose => {
                    self.save.request_close(&mut self.controller)
                }
                // Разворот или возврат окна: состояние окна знает система, а не панель.
                top_bar::TopBarAction::ToggleMaximize => {
                    // Читаем текущее состояние: развёрнутое окно возвращаем, обычное разворачиваем.
                    let maximized = context
                        .input(|input| input.viewport().maximized)
                        .unwrap_or(false);
                    // Просим окно о новом состоянии.
                    context.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
                }
                // Сворачивание окна.
                top_bar::TopBarAction::Minimize => {
                    // Просим окно свернуться.
                    context.send_viewport_cmd(ViewportCommand::Minimized(true));
                }
                // Перемещение окна за свободное место шапки.
                top_bar::TopBarAction::MoveWindow => {
                    // Просим систему вести перемещение до отпускания кнопки мыши.
                    context.send_viewport_cmd(ViewportCommand::StartDrag);
                }
            }
        }
        // Действие могло заменить документ: применяем события до отрисовки остальных панелей.
        self.flush_save_events();
    }

    // Исполняем выбранный пункт меню File.
    fn apply_file_choice(&mut self, choice: FileMenuChoice, frame_time: f64) {
        // Имя проекта нужно только для предложенного имени файла.
        let project_name = self.state.project_name.clone();
        // События файла собираются в буфер кадра и применяются в конце обработки.
        match choice {
            // Новый проект: правки сначала требуют ответа пользователя.
            FileMenuChoice::New => self
                .save
                .request_new(&mut self.controller, &mut self.save_events),
            // Открытие проекта из файла.
            FileMenuChoice::Open => self
                .save
                .request_open(&mut self.controller, &mut self.save_events),
            // Сохранение по известному пути или с выбором имени файла.
            FileMenuChoice::Save => {
                self.save
                    .request_save(&project_name, &mut self.controller, &mut self.save_events)
            }
            // Сохранение под выбранным именем файла.
            FileMenuChoice::SaveAs => self.save.request_save_as(
                &project_name,
                &mut self.controller,
                &mut self.save_events,
            ),
            // Переключатель автоматического сохранения: интервал отсчитывается от часов кадра.
            FileMenuChoice::ToggleAutosave => self.save.toggle_autosave(frame_time),
        }
        // Применяем последствия выбора в этом же кадре.
        self.flush_save_events();
    }

    // Показываем вопрос о несохранённых правках и исполняем ответ пользователя.
    fn show_unsaved_question(&mut self, ui: &mut eframe::egui::Ui) {
        // Рисование и решение разделены: тесты проверяют решение без окна.
        let Some(answer) = self.draw_unsaved_question(ui) else {
            // Пользователь ещё не ответил.
            return;
        };
        // Применяем выбор пользователя.
        self.apply_unsaved_answer(answer);
    }

    // Рисуем вопрос о несохранённых правках, если он ждёт ответа.
    fn draw_unsaved_question(&self, ui: &mut eframe::egui::Ui) -> Option<UnsavedAnswer> {
        // Вопроса нет: рисовать нечего.
        let intent = self.save.question()?;
        // Тексты вопроса живут в notices: панель их не сочиняет.
        let question = notices::unsaved_question(&self.state.project_name, intent);
        // Модальное окно забирает ввод, пока вопрос открыт.
        confirm::show(ui, &self.config, notices::UNSAVED_TITLE, &question)
    }

    // Применяем ответ пользователя на вопрос о несохранённых правках.
    fn apply_unsaved_answer(&mut self, answer: UnsavedAnswer) {
        // Переводим ответ интерфейса в решение потока работы с файлом.
        let choice = match answer {
            // Сначала записать документ.
            UnsavedAnswer::Save => UnsavedChoice::Save,
            // Выполнить действие без записи.
            UnsavedAnswer::Discard => UnsavedChoice::Discard,
            // Отказаться от действия.
            UnsavedAnswer::Cancel => UnsavedChoice::Cancel,
        };
        // Имя проекта нужно, если пользователь выбрал сохранение.
        let project_name = self.state.project_name.clone();
        // Применяем выбор пользователя.
        self.save.answer_unsaved(
            choice,
            &project_name,
            &mut self.controller,
            &mut self.save_events,
        );
        // Действие могло заменить документ или начать запись: применяем события сразу.
        self.flush_save_events();
    }

    // Применяем ответы фоновой записи и их последствия.
    fn pump_save(&mut self) {
        // Забираем буфер событий у приложения: так обработка не спорит с заимствованием.
        let mut events = core::mem::take(&mut self.save_events);
        // Ответы фоновой записи приходят к владельцу документа по метке записи.
        self.save.pump(&mut self.controller, &mut events);
        // Применяем события: замена документа и объяснения.
        self.apply_save_events(&mut events);
        // Пустой буфер возвращается приложению: следующему кадру не нужна новая память.
        self.save_events = events;
    }

    // Применяем события работы с файлом: замена документа и объяснения словами.
    fn apply_save_events(&mut self, events: &mut Vec<SaveEvent>) {
        // Разбираем события по одному.
        for event in events.drain(..) {
            // Текст готовим до переноса полей: он зависит от пути и числа недоступных источников.
            let text = notices::save_event_text(&event);
            // Часть событий меняет документ целиком.
            match event {
                // Прочитанный файл заменяет документ: он уже проверен целиком.
                SaveEvent::ProjectOpened {
                    path,
                    document,
                    written_at,
                    ..
                } => {
                    // Документ меняется целиком: приложение не собирает его по частям.
                    self.replace_document(*document, DocumentOrigin::File { written_at });
                    // Шапка показывает имя открытого файла, а не прежнее название.
                    self.state
                        .set_project_name(picker::project_name_from_path(&path));
                }
                // Новый проект тоже заменяет документ: файла у него нет.
                SaveEvent::ProjectCreated { document } => {
                    // Документ появляется с настройками по умолчанию.
                    self.replace_document(*document, DocumentOrigin::New);
                    // У нового проекта имени файла нет: возвращаем название по умолчанию.
                    self.state
                        .set_project_name(self.config.copy.project_name.clone());
                }
                // Успешная запись могла сохранить проект под новым именем файла.
                SaveEvent::Saved { path, .. } => {
                    // Шапка следует за именем файла: так проект не выглядит безымянным после Save As.
                    self.state
                        .set_project_name(picker::project_name_from_path(&path));
                }
                // Остальные события документ не меняют.
                _ => {}
            }
            // Показываем итог, если о нём есть что сказать.
            if let Some(text) = text {
                // Служебная полоса объясняет итог работы с файлом.
                self.state.notify(text);
            }
        }
    }

    // Применяем события файла, собранные обработчиками кадра.
    fn flush_save_events(&mut self) {
        // Забираем буфер событий у приложения.
        let mut events = core::mem::take(&mut self.save_events);
        // Применяем события: документ мог быть заменён целиком.
        self.apply_save_events(&mut events);
        // Пустой буфер возвращается приложению.
        self.save_events = events;
    }

    // Применяем намерения панели таймлайна: документ и настройки рабочего пространства.
    //
    // Панель не решает, кто владелец настройки: она называет вид намерения, а маршрут
    // к владельцу выбирает слой приложения. Документ по-прежнему меняет только контроллер.
    fn apply_timeline_actions(
        &mut self,
        // Намерения, собранные панелью за кадр.
        actions: Vec<timeline::TimelineAction>,
        // Контекст окна: настройки рабочего пространства применяются к нему.
        context: &eframe::egui::Context,
    ) {
        // Разбираем намерения по владельцу, сохраняя порядок кадра.
        let mut document_actions: Vec<EditorAction> = Vec::new();
        // Перебираем намерения по одному.
        for action in actions {
            // Разбираем вид намерения.
            match action {
                // Намерение над документом уходит владельцу документа.
                timeline::TimelineAction::Document(action) => document_actions.push(action),
                // Намерение над рабочим пространством уходит владельцу настроек окна.
                timeline::TimelineAction::Workspace(action) => {
                    self.workspace.apply(action, context, &self.config.layout)
                }
            }
        }
        // Действия документа идут одним маршрутом с остальными панелями.
        self.apply_actions(document_actions);
    }

    // Применяем действия панелей к документу и объясняем результат в интерфейсе.
    fn apply_actions(&mut self, actions: Vec<EditorAction>) {
        // Действия идут в том порядке, в котором их собрала панель за кадр.
        for action in actions {
            // Разбираем вид действия: правка документа или управление историей и жестом.
            match action {
                // Команда монтажа меняет документ.
                EditorAction::Command(command) => match self.controller.apply(command) {
                    // Изменение доходит до интерфейса: выделение и подпись.
                    Ok(outcome) => self.follow_change(outcome.change()),
                    // Причина отказа приходит типизированной, а не собирается из догадок.
                    Err(error) => self.state.notify(notices::command_error_text(&error)),
                },
                // Нажатие открывает жест: дальше документ меняется живым предпросмотром.
                EditorAction::BeginGesture => {
                    if let Err(error) = self.controller.begin_gesture() {
                        // Второй жест поверх открытого — ошибка связи панели и контроллера.
                        self.state.notify(notices::gesture_error_text(error));
                    }
                }
                // Отпускание подтверждает жест: история получает одну запись.
                EditorAction::CommitGesture => {
                    match self.controller.commit_gesture() {
                        // Подтверждённый жест сообщает, что именно он изменил.
                        GestureOutcome::Committed(change) => self.follow_change(&change),
                        // Жест без движения и устаревший сигнал ничего не меняют.
                        GestureOutcome::NothingChanged | GestureOutcome::AlreadyClosed => {}
                        // Подтверждение не отменяет жест: эта ветка недостижима, но описана честно.
                        GestureOutcome::Cancelled => self.resync_selection(),
                    }
                }
                // Отмена возвращает документ к состоянию до начала жеста.
                EditorAction::CancelGesture => {
                    match self.controller.cancel_gesture() {
                        // Вернувшийся документ может не содержать выделенного клипа.
                        GestureOutcome::Cancelled => self.resync_selection(),
                        // Отменять было нечего: документ и история остались прежними.
                        GestureOutcome::NothingChanged | GestureOutcome::AlreadyClosed => {}
                        // Отмена не подтверждает жест: эта ветка недостижима, но описана честно.
                        GestureOutcome::Committed(change) => self.follow_change(&change),
                    }
                }
                // Отмена последней правки идёт тем же путём, что и правки.
                EditorAction::Undo => match self.controller.undo() {
                    // Итог истории доходит до подписи и до выделения.
                    Ok(outcome) => self.follow_history(&outcome, notices::undo_notice(&outcome)),
                    // Причина отказа приходит типизированной.
                    Err(error) => self.state.notify(notices::history_error_text(error)),
                },
                // Повтор отменённой правки.
                EditorAction::Redo => match self.controller.redo() {
                    // Итог истории доходит до подписи и до выделения.
                    Ok(outcome) => self.follow_history(&outcome, notices::redo_notice(&outcome)),
                    // Причина отказа приходит типизированной.
                    Err(error) => self.state.notify(notices::history_error_text(error)),
                },
            }
        }
    }

    // Прокачиваем медиасервис: часы, актуальность документа и применение свежих событий.
    fn pump_media(&mut self, ui: &eframe::egui::Ui) {
        // Часы окна двигают сроки ответов: настоящий исполнитель пользуется своими, мок — этими.
        self.media_clock = MediaClock::from_secs(ui.input(|input| input.time));
        // Владелец документа называет актуальную версию: по ней отсеиваются устаревшие ответы.
        self.media.set_document(self.document_stamp());
        // Забираем буфер событий у приложения: так обработка событий не спорит с заимствованием.
        let mut events = core::mem::take(&mut self.media_events);
        // Прошлый кадр полностью разобрал свои события.
        events.clear();
        // Служба добавляет только те события, которые относятся к текущему документу.
        self.media.pump_into(self.media_clock, &mut events);
        // Разбираем события по одному, отдавая кадры адаптеру представления сразу.
        for event in events.drain(..) {
            // Применяем событие к интерфейсу.
            self.follow_media_event(ui.ctx(), event);
        }
        // Пустой буфер возвращается приложению: следующему кадру не нужна новая память.
        self.media_events = events;
    }

    // Применяем событие медиасервиса: кадр уходит адаптеру представления, остальное — в объяснения.
    fn follow_media_event(&mut self, context: &eframe::egui::Context, event: MediaEvent) {
        // Разбираем событие по видам.
        match event {
            // Готовый кадр становится текстурой: доменный кадр не знает про egui.
            MediaEvent::FrameReady { at, frame, .. } => {
                // Версия документа кадра — та, на которой он заказан: её же видит превью (шаг 13).
                self.frames
                    .present(context, at, self.document_stamp(), frame);
            }
            // Остальные события ничего не показывают: неудачи и отмена объясняются словами.
            other => {
                // Молчание допустимо только для событий, о которых пользователю сообщать нечего.
                if let Some(text) = notices::media_event_text(&other) {
                    // Объясняем итог в служебной полосе.
                    self.state.notify(text);
                }
            }
        }
    }

    // Отдаём актуальную версию документа: ревизия принадлежит владельцу документа.
    fn document_stamp(&self) -> DocumentStamp {
        // Значение ревизии переводится в версию документа для медиасервиса.
        DocumentStamp::of(self.controller.revision().value())
    }

    // Открыт ли жест владельца документа: панель сверяет с этим свой жест.
    fn gesture_status(&self) -> timeline::DocumentGesture {
        // Жест открывается панелью и закрывается владельцем документа.
        if self.controller.gesture_active() {
            // Транзакция жива: команды входят в неё.
            timeline::DocumentGesture::Open
        } else {
            // Транзакции нет: панель обязана закончить свой жест.
            timeline::DocumentGesture::Idle
        }
    }

    // Доступность кнопок истории: её решает владелец документа.
    fn history_buttons(&self) -> timeline::HistoryButtons {
        // Открытый жест закрывает историю: записи ещё нет, отменять нечего.
        let gesture_open = self.controller.gesture_active();
        // Панель получает готовые признаки вместе с причиной недоступности.
        timeline::HistoryButtons {
            // Отмена доступна, когда есть запись и нет открытого жеста.
            undo: history_availability(
                self.controller.can_undo(),
                gesture_open,
                notices::UNDO_EMPTY_REASON,
            ),
            // Повтор доступен по тому же правилу.
            redo: history_availability(
                self.controller.can_redo(),
                gesture_open,
                notices::REDO_EMPTY_REASON,
            ),
        }
    }

    // Читаем общий ввод кадра, важный для жеста: Escape отменяет редактирование.
    fn follow_gesture_input(&mut self, ui: &eframe::egui::Ui) {
        // Без открытого жеста Escape принадлежит другим слоям интерфейса (шаг 19).
        if !self.controller.gesture_active() {
            // Ничего не забираем у остальных обработчиков ввода.
            return;
        }
        // Escape возвращает документ к состоянию до начала жеста и не оставляет записи истории.
        if ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
            // Гасим перетаскивание: после отмены дальнейшее движение мыши не меняет документ.
            ui.ctx().stop_dragging();
            // Отменяем жест тем же маршрутом, что и кнопка отмены.
            self.apply_actions(vec![EditorAction::CancelGesture]);
        }
    }

    // Закрываем жест, который панель не подтвердила: подтверждение важнее зависшего предпросмотра.
    fn close_orphan_gesture(&mut self, ui: &eframe::egui::Ui) {
        // Закрывать нечего, если жест уже подтверждён или отменён панелью.
        if !self.controller.gesture_active() {
            // Панель распорядилась жестом сама.
            return;
        }
        // Окно потеряло фокус: отпускание кнопки мыши могло не дойти до панели.
        // Мышь отпущена: подтверждения не было, значит объект жеста мог исчезнуть из кадра.
        let (window_lost_focus, pointer_released) =
            ui.input(|input| (!input.focused, !input.pointer.any_down()));
        // Разбираем оба случая одним подтверждением: значение, до которого довели, остаётся.
        if window_lost_focus || pointer_released {
            // Подтверждаем жест: пользователь не теряет результат перетаскивания.
            self.apply_actions(vec![EditorAction::CommitGesture]);
        }
    }

    // Реагируем на Undo/Redo: подпись и проверка выделения по вернувшемуся документу.
    fn follow_history(&mut self, outcome: &HistoryOutcome, notice: &'static str) {
        // Документ сменил состояние: выделение могло остаться на исчезнувшем объекте.
        if outcome.is_restored() {
            // Проверяем выделение по текущему документу.
            self.resync_selection();
            // Маркер мог исчезнуть из восстановленного документа: выбор проверяется заново.
            self.resync_marker();
        }
        // Подпись объясняет, что сделала история: отменила, повторила или ничего не нашла.
        self.state.notify(notice);
    }

    // Снимаем выделение с объектов, которых больше нет в документе.
    fn resync_selection(&mut self) {
        // Читаем документ: он решает, какие идентификаторы ещё существуют.
        let document = self.controller.document();
        // Оставляем в выделении только живые клипы: отменённое удаление и разрез меняют состав.
        self.state
            .retain_selection(|clip_id| document.clip(clip_id).is_some());
    }

    // Снимаем выбор с маркера, которого больше нет в документе.
    fn resync_marker(&mut self) {
        // Читаем документ: он решает, какие маркеры ещё стоят на линейке.
        let document = self.controller.document();
        // В документе маркеры отсортированы по времени: поиск идёт по идентификатору.
        let markers = document.markers();
        // Оставляем в выборе только живой маркер: отмена правки могла вернуть прежний состав.
        self.state
            .marker
            .retain(|marker| markers.iter().any(|existing| existing.id() == marker));
    }

    // Реагируем на изменение документа: выделение — состояние интерфейса, а не документа.
    fn follow_change(&mut self, change: &DocumentChange) {
        // Разбираем описание изменения по видам.
        match change {
            // Группа применяется целиком: реагируем на каждую часть по порядку.
            DocumentChange::Group(parts) => {
                for part in parts {
                    // Каждая часть группы обновляет интерфейс по своим правилам.
                    self.follow_change(part);
                }
            }
            // Разрез выделяет правую часть: следующая команда остаётся предсказуемой.
            DocumentChange::ClipSplit { right, .. } => self.state.select_clip(*right),
            // Новый клип сразу выделяется: он доступен инспектору без лишнего клика.
            DocumentChange::ClipInserted { clip, .. } => self.state.select_clip(*clip),
            // Удалённый клип не должен остаться в выделении: снимаем его сразу.
            DocumentChange::ClipDeleted { clip } if self.state.is_clip_selected(*clip) => {
                self.state.toggle_clip_selection(*clip);
            }
            // Новый маркер сразу выбирается: кнопки удаления и переименования готовы к работе.
            DocumentChange::MarkerAdded { marker } => self.state.marker.select(*marker),
            // Удалённый маркер не должен остаться выбранным: поле имени тоже закрывается.
            DocumentChange::MarkerDeleted { marker } if self.state.marker.is_selected(*marker) => {
                self.state.marker.retain(|_| false);
                self.state.marker.close_editor();
            }
            // Новая дорожка и переезд клипа не меняют выделение: клип остаётся тем же.
            _ => {}
        }
        // Маркер мог исчезнуть другой командой: выбор проверяется по документу целиком.
        // Иначе кнопка удаления указывала бы на маркер, которого уже нет.
        self.resync_marker();
        // Подтверждение словами получают только заметные команды.
        if let Some(text) = notices::change_notice(change) {
            self.state.notify(text);
        }
    }
}

// Тесты кадра интерфейса: рисуем настоящий кадр без окна и без GPU.
/// Доступность кнопки истории вместе с причиной недоступности.
///
/// Причина нужна не для красоты: выключенная кнопка объясняет в подсказке, что именно её
/// выключило — открытая правка или пустая история. Без причины пользователь видит только
/// погашенный значок и не понимает, чего ждать.
fn history_availability(
    // Может ли кнопка выполнить своё действие прямо сейчас.
    can_act: bool,
    // Открыта ли правка, которая ещё не стала записью истории.
    gesture_open: bool,
    // Причина для случая, когда истории просто нет.
    empty_reason: &'static str,
) -> Availability {
    // Разбираем оба случая: они объясняются разными словами.
    match (can_act, gesture_open) {
        // Действие возможно: объяснять нечего.
        (true, _) => Availability::enabled(),
        // Правка ещё не закончилась: записи истории пока нет.
        (false, true) => Availability::disabled(notices::HISTORY_BUSY_REASON),
        // Отменять или повторять нечего: причина называет это прямо.
        (false, false) => Availability::disabled(empty_reason),
    }
}

#[cfg(test)]
mod tests;
// Тесты пути кадра медиасервиса: тот же headless-кадр, но с управляемым моком.
#[cfg(test)]
mod media_tests;
// Тесты компоновки окна: размеры панелей, прокрутка инспектора и масштаб интерфейса.
#[cfg(test)]
mod layout_tests;
// Тесты работы с файлом проекта: запись, чтение, предупреждение и autosave.
#[cfg(test)]
mod save_tests;
// Тесты жестов таймлайна сквозным путём: панель → действие → документ.
#[cfg(test)]
mod gesture_tests;
// Режимы монтажа шага 11: прилипание, магнит и связь клипов.
#[cfg(test)]
mod edit_modes_tests;
// Связанные клипы шага 11: пара едет, режется и удаляется вместе.
#[cfg(test)]
mod link_tests;
// Маркеры линейки шага 11: постановка, выбор, перетаскивание и удаление.
#[cfg(test)]
mod marker_tests;
