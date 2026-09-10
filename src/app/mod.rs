//! Владелец интерфейса: собирает панели и хранит состояние.

use eframe::egui::{
    CentralPanel, Color32, CornerRadius, Frame, Key, Margin, Modifiers, Panel, Shadow, Stroke,
    ViewportCommand, Visuals,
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
use crate::model::fixtures::Fixture;
// Импортируем модель проекта: она приходит при замене документа целиком.
use crate::model::project::Project;
use crate::state::UiState;
// Импортируем панели окна: они собирают кадр.
use crate::ui::{inspector, left_library, notices, preview, status_bar, timeline, top_bar};
// Импортируем доступность контролов: кнопки истории гаснут, когда отменять нечего.
use crate::widgets::chrome::{panel_frame, panel_frame_with_margin};
use crate::widgets::control::Availability;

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
}

impl EditorApp {
    // Создаём приложение с набором данных по умолчанию: текущий вид сохраняется.
    pub fn new(config: AppConfig) -> Self {
        // Делегируем сборку явному выбору набора данных.
        Self::with_fixture(config, Fixture::default_fixture())
    }

    // Создаём приложение с выбранным набором данных: точка выбора для разработки и тестов.
    pub fn with_fixture(config: AppConfig, fixture: Fixture) -> Self {
        // Копируем имя проекта из конфига в начальное состояние.
        let name = config.copy.project_name.clone();
        // Разбираем набор: документ уходит контроллеру, каталог — бэкенду библиотеки.
        let (document, library) = fixture.into_parts();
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
    fn apply_theme(&self, ui: &mut eframe::egui::Ui) {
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
        ui.ctx().set_visuals(visuals);
        {
            let style = ui.style_mut();
            style.spacing.item_spacing = eframe::egui::vec2(6.0, 4.0);
            style.spacing.button_padding = eframe::egui::vec2(8.0, 4.0);
            style.spacing.window_margin = Margin::ZERO;
            style.spacing.menu_margin = Margin::same(4);
        }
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
        self.apply_theme(ui);
        // Прокачиваем медиасервис до панелей: свежий кадр этого кадра смогут нарисовать (шаг 13).
        self.pump_media(ui);
        // Применяем ответы фоновой записи до панелей: подпись сохранения уже свежая.
        self.pump_save();
        // Читаем ввод жеста до отрисовки панелей: Escape отменяет жест, начатый раньше.
        self.follow_gesture_input(ui);
        let frame_time = ui.input(|input| input.time);
        // Читаем настройки проекта: размер кадра и частоту кадров вместо прежних констант.
        let settings = self.controller.document().settings();
        // Длительность последовательности считается по содержимому всех дорожек документа.
        let duration = self.controller.document().content_duration();
        if self.state.tick_playback(frame_time, duration) {
            ui.ctx().request_repaint();
        }
        let top_bar_actions = Panel::top("top_bar")
            .exact_size(self.config.layout.top_bar_height)
            .frame(panel_frame_with_margin(
                self.config.theme.panel_bg,
                Margin::ZERO,
            ))
            .show(ui, |ui| {
                // Шапка получает состояние файла проекта: подпись и содержимое меню File.
                let file = top_bar::FileStatus {
                    // Состояние сохранности считает владелец документа, а не шапка.
                    save: self.controller.save_state(),
                    // Путь файла проекта знает поток работы с файлом.
                    location: self.save.location(),
                    // Время последней записи приходит от успешной записи, а не от часов кадра.
                    saved_at: self.controller.saved_at(),
                    // Включено ли автоматическое сохранение.
                    autosave: self.save.autosave_enabled(),
                };
                // Шапка возвращает действия: меню файла и просьбу закрыть окно.
                top_bar::show(ui, &mut self.state, &self.config, file)
            })
            // Забираем действия, которые собрала шапка.
            .inner;
        // Действия шапки исполняет приложение: документ меняется только здесь.
        // Часы кадра нужны переключателю автоматического сохранения: от них считается интервал.
        self.apply_top_bar_actions(top_bar_actions, frame_time);
        // Служебную полосу регистрируем раньше таймлайна, чтобы она легла ниже него.
        Panel::bottom("status_bar")
            .exact_size(self.config.layout.status_bar_height)
            .frame(panel_frame(self.config.theme.window_bg))
            .show(ui, |ui| {
                // Статус читает документ: у панели нет права менять его.
                status_bar::show(ui, &self.state, &self.config, self.controller.document());
            });
        let timeline_actions = Panel::bottom("timeline")
            .exact_size(self.config.layout.timeline_height)
            .frame(panel_frame(self.config.theme.timeline_bg))
            .show(ui, |ui| {
                // Доступность кнопок истории считает владелец документа, а не панель.
                let history = self.history_buttons();
                // Таймлайн получает документ только на чтение и возвращает действия.
                timeline::show(
                    ui,
                    &mut self.state,
                    &self.config,
                    self.controller.document(),
                    history,
                )
            })
            // Забираем действия, которые собрала панель.
            .inner;
        // Применяем действия таймлайна до отрисовки инспектора: он увидит свежий документ.
        self.apply_actions(timeline_actions);
        // Карточки берём у владельца каталога: панель не создаёт данные сама.
        let cards = self.backend.library().for_tab(self.state.library.tab);
        Panel::left("library")
            .resizable(true)
            .default_size(self.config.layout.left_width)
            .frame(panel_frame(self.config.theme.panel_bg))
            .show(ui, |ui| {
                // Карточки берём из каталога владельца данных, а не создаём в панели.
                left_library::show(ui, &mut self.state, &self.config, cards);
            });
        let inspector_actions = Panel::right("inspector")
            .resizable(true)
            .default_size(self.config.layout.right_width)
            .frame(panel_frame(self.config.theme.panel_bg))
            .show(ui, |ui| {
                // Инспектор получает выбранный клип только для чтения: стиль он правит в копии.
                let selected_clip = self
                    .state
                    .selected_clip
                    .and_then(|clip_id| self.controller.document().clip(clip_id));
                // Размер кадра проекта приходит из настроек: инспектор не держит 1920×1080.
                inspector::show(
                    ui,
                    &mut self.state,
                    &self.config,
                    selected_clip,
                    settings.frame_size(),
                )
            })
            // Правки свойств доходят до документа действиями панели.
            .inner;
        // Применяем действия инспектора: документ меняется только здесь.
        self.apply_actions(inspector_actions);
        CentralPanel::default()
            .frame(Frame::new().fill(self.config.theme.window_bg))
            .show(ui, |ui| {
                // Превью читает тот же выбранный клип без мутации.
                let selected_clip = self
                    .state
                    .selected_clip
                    .and_then(|clip_id| self.controller.document().clip(clip_id));
                preview::show(
                    ui,
                    &mut self.state,
                    &self.config,
                    selected_clip,
                    settings,
                    duration,
                );
            });
        // Поверх панелей показываем вопрос о несохранённых правках, если он есть.
        self.show_unsaved_question(ui);
        // После панелей закрываем жест, который никто не подтвердил: объект мог исчезнуть из кадра.
        self.close_orphan_gesture(ui);
        // Автоматическое сохранение срабатывает по часам кадра, но пишет настоящий файл.
        let now = ui.input(|input| input.time);
        self.save
            .tick_autosave(now, &mut self.controller, &mut self.save_events);
        // Запись могла начаться прямо сейчас: применяем её последствия в этом же кадре.
        self.flush_save_events();
        // Просьба закрыть окно приходит и от системы, и от кнопки шапки.
        if ui.ctx().input(|input| input.viewport().close_requested()) {
            // При несохранённых правках закрытие сначала требует ответа пользователя.
            self.save.request_close(&mut self.controller);
            // Отменяем закрытие: приложение само решит, когда закрывать окно.
            ui.ctx().send_viewport_cmd(ViewportCommand::CancelClose);
        }
        // Разрешение закрыть окно выдаёт поток файла: без правок или после ответа пользователя.
        if self.save.take_close_approval() {
            // Закрываем окно только по этому разрешению.
            ui.ctx().send_viewport_cmd(ViewportCommand::Close);
        }
    }

    // Исполняем действия шапки: меню файла и просьбу закрыть окно.
    fn apply_top_bar_actions(
        &mut self,
        // Действия, собранные шапкой за кадр.
        actions: Vec<top_bar::TopBarAction>,
        // Время кадра в секундах: от него отсчитывается интервал автоматического сохранения.
        frame_time: f64,
    ) {
        // Действия идут в порядке, в котором их собрала шапка.
        for action in actions {
            // Разбираем вид действия.
            match action {
                // Пункт меню File.
                top_bar::TopBarAction::File(choice) => self.apply_file_choice(choice, frame_time),
                // Просьба закрыть окно: несохранённые правки сначала требуют ответа.
                top_bar::TopBarAction::RequestClose => {
                    self.save.request_close(&mut self.controller)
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
        }
        // Подпись объясняет, что сделала история: отменила, повторила или ничего не нашла.
        self.state.notify(notice);
    }

    // Снимаем выделение, если оно указывает на объект, которого больше нет в документе.
    fn resync_selection(&mut self) {
        // Читаем выделение интерфейса: документ о нём не знает.
        let Some(clip_id) = self.state.selected_clip else {
            // Без выделения проверять нечего.
            return;
        };
        // Отменённое удаление или разрез меняют состав клипов.
        if self.controller.document().clip(clip_id).is_none() {
            // Снимаем выделение: панели не должны показывать свойства исчезнувшего клипа.
            self.state.clear_selection();
        }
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
                self.state.clear_selection();
            }
            // Остальные изменения выделения не касаются.
            _ => {}
        }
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
// Тесты работы с файлом проекта: запись, чтение, предупреждение и autosave.
#[cfg(test)]
mod save_tests;
