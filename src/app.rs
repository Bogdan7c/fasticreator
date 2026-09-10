//! Владелец интерфейса: собирает панели и хранит состояние.

use eframe::egui::{
    CentralPanel, Color32, CornerRadius, Frame, Margin, Panel, Shadow, Stroke, Visuals,
};

use crate::backend::{StubBackend, EditorBackend};
use crate::config::AppConfig;
use crate::model::fixtures::Fixture;
use crate::state::UiState;
use crate::ui::{inspector, left_library, preview, status_bar, timeline, top_bar};
use crate::widgets::chrome::{panel_frame, panel_frame_with_margin};

pub struct EditorApp {
    config: AppConfig,
    state: UiState,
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
        // Собираем приложение из конфига, состояния и заглушки с набором данных.
        Self {
            // Конфиг темы, геометрии и подписей.
            config,
            // Начальное состояние интерфейса.
            state: UiState::with_project_name(name),
            // Начинка владеет документом и каталогом библиотеки набора.
            backend: Box::new(StubBackend::from_fixture(fixture)),
        }
    }
    #[allow(dead_code)]
    pub fn attach_backend(&mut self, new: Box<dyn EditorBackend>) {
        self.backend = new;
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
        let settings = self.backend.project().settings();
        // Длительность последовательности считается по содержимому всех дорожек документа.
        let duration = self.backend.project().content_duration();
        if self
            .state
            .tick_playback(frame_time, duration)
        {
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
                status_bar::show(
                    ui,
                    &self.state,
                    &self.config,
                    self.backend.project(),
                );
            });
        Panel::bottom("timeline")
            .exact_size(self.config.layout.timeline_height)
            .frame(panel_frame(self.config.theme.timeline_bg))
            .show(ui, |ui| {
                timeline::show(
                    ui,
                    &mut self.state,
                    &self.config,
                    self.backend.project_mut(),
                );
            });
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
        Panel::right("inspector")
            .resizable(true)
            .default_size(self.config.layout.right_width)
            .frame(panel_frame(self.config.theme.panel_bg))
            .show(ui, |ui| {
                // Инспектор получает сам клип: стиль и скорость живут в нём, а не в копии стиля.
                let clip = self
                    .state
                    .selected_clip
                    .and_then(|clip_id| self.backend.project_mut().clip_mut(clip_id));
                // Размер кадра проекта приходит из настроек: инспектор не держит 1920×1080.
                inspector::show(ui, &mut self.state, &self.config, clip, settings.frame_size());
            });
        CentralPanel::default()
            .frame(Frame::new().fill(self.config.theme.window_bg))
            .show(ui, |ui| {
                // Превью читает тот же выбранный клип без мутации.
                let selected_clip = self
                    .state
                    .selected_clip
                    .and_then(|clip_id| self.backend.project().clip(clip_id));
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
}

// Тесты кадра интерфейса: рисуем настоящий кадр без окна и без GPU.
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    // Импортируем всё из родительского модуля приложения.
    use super::*;
    // Импортируем наборы данных для проверки выбора сценария.
    use crate::model::fixtures::FixtureId;
    // Импортируем egui-типы, нужные headless-кадру.
    use eframe::egui::{Context, Pos2, RawInput, Rect, Shape, Vec2};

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

    // Прогоняем кадр интерфейса без окна и возвращаем подписи, которые кадр нарисовал.
    fn run_headless_frame(app: &mut EditorApp) -> Vec<String> {
        // Создаём контекст egui без окна, без GPU и без драйверов.
        let context = Context::default();
        // Задаём размер экрана, иначе панели получат вырожденную геометрию.
        let input = RawInput {
            // Экран начинается в нуле и совпадает по размеру со стартовым окном.
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, HEADLESS_WINDOW)),
            // Остальной ввод оставляем пустым: мышь и клавиатура не участвуют.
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
        let document_before = app.backend.project().clone();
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
        assert_eq!(app.backend.project(), &document_before);
        // Рисуем второй кадр: панели обязаны только читать модель.
        let second = run_headless_frame(&mut app);
        // Документ остаётся тем же и после второго кадра.
        assert_eq!(app.backend.project(), &document_before);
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
                app.backend.project().settings().label(),
                // Подставляем число дорожек набора.
                app.backend.project().tracks().len(),
                // Подставляем число клипов набора.
                app.backend.project().clip_count(),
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
