//! Владелец интерфейса: собирает панели и хранит состояние.

use eframe::egui::{
    CentralPanel, Color32, CornerRadius, Frame, Margin, Panel, Shadow, Stroke, Visuals,
};

use crate::backend::{EditorBackend, StubBackend};
use crate::config::AppConfig;
// Импортируем владельца документа и типы его команд: интерфейс меняет проект только ими.
use crate::editor::{DocumentChange, EditorCommand, EditorController};
use crate::model::fixtures::Fixture;
use crate::state::UiState;
use crate::ui::{inspector, left_library, notices, preview, status_bar, timeline, top_bar};
use crate::widgets::chrome::{panel_frame, panel_frame_with_margin};

pub struct EditorApp {
    config: AppConfig,
    state: UiState,
    // Единственный владелец документа монтажа: панели получают его только на чтение.
    controller: EditorController,
    // Начинка движка: сейчас отдаёт каталог библиотеки, позже — медиасервисы.
    backend: Box<dyn EditorBackend>,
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
        }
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
        let frame_time = ui.input(|input| input.time);
        // Читаем настройки проекта: размер кадра и частоту кадров вместо прежних констант.
        let settings = self.controller.document().settings();
        // Длительность последовательности считается по содержимому всех дорожек документа.
        let duration = self.controller.document().content_duration();
        if self.state.tick_playback(frame_time, duration) {
            ui.ctx().request_repaint();
        }
        Panel::top("top_bar")
            .exact_size(self.config.layout.top_bar_height)
            .frame(panel_frame_with_margin(
                self.config.theme.panel_bg,
                Margin::ZERO,
            ))
            .show(ui, |ui| {
                top_bar::show(ui, &mut self.state, &self.config);
            });
        // Служебную полосу регистрируем раньше таймлайна, чтобы она легла ниже него.
        Panel::bottom("status_bar")
            .exact_size(self.config.layout.status_bar_height)
            .frame(panel_frame(self.config.theme.window_bg))
            .show(ui, |ui| {
                // Статус читает документ: у панели нет права менять его.
                status_bar::show(ui, &self.state, &self.config, self.controller.document());
            });
        let timeline_commands = Panel::bottom("timeline")
            .exact_size(self.config.layout.timeline_height)
            .frame(panel_frame(self.config.theme.timeline_bg))
            .show(ui, |ui| {
                // Таймлайн получает документ только на чтение и возвращает команды.
                timeline::show(
                    ui,
                    &mut self.state,
                    &self.config,
                    self.controller.document(),
                )
            })
            // Забираем команды, которые собрала панель.
            .inner;
        // Применяем команды таймлайна до отрисовки инспектора: он увидит свежий документ.
        self.apply_commands(timeline_commands);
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
        let inspector_commands = Panel::right("inspector")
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
            // Правки свойств доходят до документа командами панели.
            .inner;
        // Применяем команды инспектора: документ меняется только здесь.
        self.apply_commands(inspector_commands);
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
    }

    // Применяем команды панелей к документу и объясняем результат в интерфейсе.
    fn apply_commands(&mut self, commands: Vec<EditorCommand>) {
        // Команды идут в том порядке, в котором их собрала панель за кадр.
        for command in commands {
            // Разбираем результат владельца документа.
            match self.controller.apply(command) {
                // Изменение доходит до интерфейса: выделение и подпись.
                Ok(outcome) => self.follow_change(outcome.change()),
                // Причина отказа приходит типизированной, а не собирается из догадок.
                Err(error) => self.state.notify(notices::command_error_text(&error)),
            }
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
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    // Импортируем всё из родительского модуля приложения.
    use super::*;
    // Импортируем наборы данных для проверки выбора сценария.
    use crate::model::fixtures::FixtureId;
    // Импортируем egui-типы, нужные headless-кадру и проверке клика.
    use eframe::egui::{
        Context, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, Vec2,
    };

    // Размер headless-окна совпадает со стартовым размером окна в main.rs.
    const HEADLESS_WINDOW: Vec2 = Vec2::new(1360.0, 780.0);

    // Подписи по одной на каждую из шести зон: они доказывают охват полного кадра.
    const PANEL_MARKERS: [&str; 6] = [
        // Верхняя шапка: имя проекта по умолчанию.
        "Untitled",
        // Левая библиотека: кнопка ввоза файлов.
        "Import",
        // Центральный плеер: заголовок панели.
        "Player",
        // Правая панель свойств: состояние без выделения клипа.
        "Select a clip to edit its properties.",
        // Нижний таймлайн: имя видеодорожки эталонного набора.
        "Cover",
        // Служебная полоса статуса: версия макета.
        "OpenCut 0.1",
    ];

    // Номера кнопок тулбара таймлайна в порядке отрисовки: панель рисует их слева направо.
    const DELETE_BUTTON_INDEX: usize = 6;
    // Кнопка маркера идёт сразу за удалением.
    const MARKER_BUTTON_INDEX: usize = 7;

    // Прогоняем кадр интерфейса без окна и возвращаем подписи, которые кадр нарисовал.
    fn run_headless_frame(app: &mut EditorApp) -> Vec<String> {
        // Создаём контекст egui без окна, без GPU и без драйверов.
        let context = Context::default();
        // Гоняем один кадр без ввода: мышь и клавиатура не участвуют.
        run_frame(&context, app, Vec::new(), 0.0)
    }

    // Прогоняем один кадр в готовом контексте: ввод и время приходят от теста.
    // Контекст переиспользуется там, где важно состояние взаимодействия (нажатие мыши).
    fn run_frame(
        context: &Context,
        app: &mut EditorApp,
        events: Vec<Event>,
        time: f64,
    ) -> Vec<String> {
        // Задаём размер экрана, иначе панели получат вырожденную геометрию.
        let input = RawInput {
            // Экран начинается в нуле и совпадает по размеру со стартовым окном.
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, HEADLESS_WINDOW)),
            // Время кадра нужно egui для разбора клика и жестов.
            time: Some(time),
            // События ввода приходят от теста.
            events,
            // Остальной ввод пуст.
            ..RawInput::default()
        };
        // Рисуем полный кадр тем же путём, что и настоящее окно приложения.
        let mut output = context.run_ui(input, |ui| app.compose(ui));
        // Текстуры шрифтов в тесте не загружаются: подтверждаем их, как требует egui.
        output.textures_delta.clear();
        // Собираем подписи всех фигур кадра для проверок охвата панелей.
        let mut texts = Vec::new();
        // Панели вкладывают свои фигуры в общий список кадра.
        for clipped in &output.shapes {
            // Обходим каждую фигуру кадра.
            collect_text(&clipped.shape, &mut texts);
        }
        // Возвращаем собранные подписи.
        texts
    }

    // Нажимаем и отпускаем левую кнопку мыши в точке: так проверяется настоящий клик.
    // Кадры идут в одном контексте, иначе egui потеряет состояние нажатия.
    fn run_headless_click(context: &Context, app: &mut EditorApp, at: Pos2) {
        // Кадр с нажатием: egui запоминает, какая кнопка под курсором.
        run_frame(context, app, pointer_events(at, true), 0.0);
        // Кадр с отпусканием: клик доходит до панели и превращается в команду.
        run_frame(context, app, pointer_events(at, false), 0.05);
    }

    // Собираем события мыши: перевести курсор в точку и нажать или отпустить кнопку.
    fn pointer_events(at: Pos2, pressed: bool) -> Vec<Event> {
        vec![
            // Курсор встаёт в точку клика.
            Event::PointerMoved(at),
            // Левая кнопка мыши нажимается или отпускается в той же точке.
            Event::PointerButton {
                // Точка нажатия и отпускания совпадает: клик остаётся кликом, а не перетаскиванием.
                pos: at,
                // Работаем основной кнопкой мыши.
                button: PointerButton::Primary,
                // Нажатие или отпускание.
                pressed,
                // Модификаторы не участвуют.
                modifiers: Modifiers::default(),
            },
        ]
    }

    // Считаем центр кнопки тулбара таймлайна по её номеру.
    // Размеры кнопок заданы в панели таймлайна; если они изменятся, эта проверка изменится вместе с ними.
    fn toolbar_button_center(config: &AppConfig, index: usize) -> Pos2 {
        // Отступ строки тулбара от левого края панели.
        const ROW_PADDING: f32 = 6.0;
        // Размер квадратной кнопки тулбара.
        const BUTTON_SIZE: f32 = 26.0;
        // Зазор между кнопками строки.
        const BUTTON_SPACING: f32 = 2.0;
        // Верх панели таймлайна: окно минус служебная полоса и сама панель.
        let panel_top =
            HEADLESS_WINDOW.y - config.layout.status_bar_height - config.layout.timeline_height;
        // Середина строки тулбара по вертикали: кнопки выровнены по центру строки.
        let y = panel_top + config.layout.timeline_toolbar_height / 2.0;
        // Центр кнопки по горизонтали: тулбар рисует кнопки слева направо.
        let x = ROW_PADDING + index as f32 * (BUTTON_SIZE + BUTTON_SPACING) + BUTTON_SIZE / 2.0;
        // Возвращаем точку клика по кнопке.
        Pos2::new(x, y)
    }

    // Рекурсивно собираем текст фигур кадра: панели вкладывают фигуры списком.
    fn collect_text(shape: &Shape, out: &mut Vec<String>) {
        // Разбираем фигуру по видам, которые несут текст.
        match shape {
            // Текстовая фигура отдаёт нарисованную строку.
            Shape::Text(text) => out.push(text.galley.text().to_string()),
            // Вложенный список фигур обходим по порядку.
            Shape::Vec(shapes) => {
                // Проходим по вложенным фигурам.
                for shape in shapes {
                    // Спускаемся на уровень глубже.
                    collect_text(shape, out);
                }
            }
            // Остальные фигуры текста не несут.
            _ => {}
        }
    }

    // Смоук полного кадра: рисуются все зоны, документ от отрисовки не меняется.
    #[test]
    fn full_frame_paints_every_panel_without_touching_document() {
        // Открываем приложение с эталонным набором данных.
        let mut app = EditorApp::new(AppConfig::default());
        // Запоминаем документ до отрисовки для честного сравнения.
        let document_before = app.document().clone();
        // Рисуем первый кадр и собираем его подписи.
        let first = run_headless_frame(&mut app);
        // Утверждаем, что каждая зона нарисовала свою подпись.
        for marker in PANEL_MARKERS {
            assert!(
                // Ищем точное совпадение подписи в кадре.
                first.iter().any(|text| text == marker),
                // Сообщаем, какая зона не нарисовалась.
                "кадр не нарисовал подпись {marker:?}"
            );
        }
        // Простая отрисовка не имеет права менять документ проекта.
        assert_eq!(app.document(), &document_before);
        // Рисуем второй кадр: панели обязаны только читать модель.
        let second = run_headless_frame(&mut app);
        // Документ остаётся тем же и после второго кадра.
        assert_eq!(app.document(), &document_before);
        // Подписи зон повторяются во втором кадре: вид не плывёт между кадрами.
        for marker in PANEL_MARKERS {
            assert!(
                // Ищем ту же подпись во втором кадре.
                second.iter().any(|text| text == marker),
                // Сообщаем, какая зона пропала во втором кадре.
                "второй кадр потерял подпись {marker:?}"
            );
        }
    }

    // Проверяем путь команды целиком: клик по кнопке панели меняет документ владельца.
    #[test]
    fn toolbar_click_changes_document_through_controller() {
        // Открываем приложение с эталонным набором данных.
        let mut app = EditorApp::new(AppConfig::default());
        // Берём клип видеодорожки эталонного набора по устойчивому идентификатору.
        let video_clip = app.document().tracks()[2].clips()[0].id();
        // Выделяем его: без выделения удаление отклоняется с понятной причиной.
        app.state.select_clip(video_clip);
        // Контекст один на все кадры: состояние нажатия живёт в нём.
        let context = Context::default();
        // Первый кадр раскладывает панели и запоминает геометрию тулбара.
        let _ = run_frame(&context, &mut app, Vec::new(), 0.0);
        // Точку клика считаем до заимствования приложения: конфиг остаётся доступен по чтению.
        let delete_button = toolbar_button_center(&app.config, DELETE_BUTTON_INDEX);
        // Клик по кнопке удаления проходит путь панель → команда → документ.
        run_headless_click(&context, &mut app, delete_button);
        // Клип исчез из документа: команда дошла до владельца документа.
        assert!(app.document().clip(video_clip).is_none());
        // В документе остался только второй клип эталонного набора.
        assert_eq!(app.document().clip_count(), 1);
        // Выделение снято: интерфейс не держит идентификатор удалённого клипа.
        assert!(app.state.selected_clip.is_none());
        // Точку клика по кнопке маркера считаем так же заранее.
        let marker_button = toolbar_button_center(&app.config, MARKER_BUTTON_INDEX);
        // Клик по кнопке маркера ставит маркер в документ, а не в UI-состояние.
        run_headless_click(&context, &mut app, marker_button);
        // Маркер оказался содержимым проекта: его видит документ, а не панель.
        assert_eq!(app.document().markers().len(), 1);
    }

    // Проверяем, что каждый набор данных доходит до отрисовки без паники.
    #[test]
    fn every_fixture_renders_its_document() {
        // Перебираем все наборы шага подготовки.
        for id in FixtureId::ALL {
            // Открываем приложение с этим набором данных.
            let mut app = EditorApp::with_fixture(AppConfig::default(), Fixture::load(id));
            // Рисуем полный кадр и собираем подписи.
            let texts = run_headless_frame(&mut app);
            // Статусная полоса берёт настройки, дорожки и клипы прямо из документа набора.
            let expected = format!(
                // Шаблон совпадает с подписью служебной полосы.
                "{}   Tracks: {}   Clips: {}",
                // Подставляем настройки проекта из документа.
                app.document().settings().label(),
                // Подставляем число дорожек набора.
                app.document().tracks().len(),
                // Подставляем число клипов набора.
                app.document().clip_count(),
            );
            // Утверждаем, что данные набора действительно попали в кадр.
            assert!(
                // Ищем подпись состава проекта в кадре.
                texts.iter().any(|text| text == &expected),
                // Сообщаем, какой набор не показал свой состав.
                "набор {} не показал состав проекта в кадре",
                id.token()
            );
        }
    }
}
