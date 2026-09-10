//! Миниатюра видеокадра: рисованная заглушка 16:9 с бейджем длительности.
//! Настоящий кадр даст декодер, пока рисуем тёмную сцену-силуэт.

// Импортируем контекст для размещения виджета.
use eframe::egui::Ui;
// Импортируем вектор размера миниатюры.
use eframe::egui::Vec2;
// Импортируем отклик кликабельности.
use eframe::egui::Response;
// Импортируем чувствительность к кликам.
use eframe::egui::Sense;
// Импортируем точку для фигур сцены.
use eframe::egui::Pos2;
// Импортируем цвет заливок.
use eframe::egui::Color32;
// Импортируем обводку рамки выделения.
use eframe::egui::Stroke;
// Импортируем якорь текста бейджа.
use eframe::egui::Align2;
// Импортируем шрифт бейджа.
use eframe::egui::FontId;
// Импортируем конфиг для цветов темы.
use crate::config::AppConfig;
use crate::widgets::chrome::draw_focus_ring;
use crate::widgets::control::{Availability, ControlState, Selection, selection_stroke};

// Рисуем миниатюру кадра заданной ширины, возвращаем отклик клика.
pub fn frame_thumbnail(
    // Контекст панели, куда рисуем миниатюру.
    ui: &mut Ui,
    // Ширина миниатюры, высота считается 16:9.
    width: f32,
    // Подпись длительности для бейджа, например "00:06".
    duration: &str,
    // Отметка выбора карточки для бирюзовой рамки.
    selection: Selection,
    // Конфиг с цветами рамок.
    config: &AppConfig,
) -> Response {
    // Считаем высоту миниатюры по пропорции 16:9.
    let height = width * 9.0 / 16.0;
    // Резервируем место под миниатюру с чувствительностью к клику.
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    // Берём живописца, обрезанного прямоугольником миниатюры.
    let painter = ui.painter_at(rect);
    // Заливаем фон миниатюры почти чёрным.
    painter.rect_filled(rect, 4.0, Color32::from_rgb(10, 12, 14));
    // Рисуем дальнее пятно сцены приглушённым зелёно-серым.
    painter.circle_filled(
        // Центр пятна левее середины кадра.
        Pos2::new(rect.left() + width * 0.35, rect.top() + height * 0.45),
        // Радиус пятна от ширины миниатюры.
        width * 0.16,
        // Приглушённый зеленоватый цвет силуэта.
        Color32::from_rgb(38, 52, 44),
    );
    // Рисуем ближнее пятно сцены чуть светлее.
    painter.circle_filled(
        // Центр пятна правее середины кадра.
        Pos2::new(rect.left() + width * 0.65, rect.top() + height * 0.5),
        // Радиус второго пятна поменьше.
        width * 0.13,
        // Второй оттенок силуэта.
        Color32::from_rgb(52, 58, 52),
    );
    // Рисуем нижнюю полосу переднего плана.
    painter.rect_filled(
        // Полоса занимает нижнюю треть кадра.
        eframe::egui::Rect::from_min_max(
            // Левый верхний угол полосы.
            Pos2::new(rect.left(), rect.top() + height * 0.68),
            // Правый нижний угол кадра.
            rect.right_bottom(),
        ),
        // Скругляем только низ за счёт малой величины.
        2.0,
        // Тёмный цвет переднего плана.
        Color32::from_rgb(20, 24, 22),
    );
    // Рисуем тонкую внутреннюю границу кадра.
    painter.rect_stroke(
        // Обводим весь прямоугольник миниатюры.
        rect.shrink(0.5),
        // Скругление границы 4 пикселя.
        4.0,
        // Тонкая серая обводка.
        Stroke::new(1.0, Color32::from_rgb(52, 56, 64)),
        // Линия строго по краю.
        eframe::egui::StrokeKind::Inside,
    );
    // Рамка выделения рисуется всегда: у невыбранной карточки она прозрачная.
    // Доступность полная: карточку библиотеки панель не выключает.
    let state = ControlState::of(&response, selection, Availability::enabled());
    painter.rect_stroke(
        // Обводим с отступом наружу на 1 пиксель.
        rect.expand(1.0),
        // Скругление рамки 5 пикселей.
        5.0,
        // Бирюзовая обводка 2 пикселя только у выбранной карточки.
        selection_stroke(&config.theme, state, 2.0),
        // Линия строго по краю.
        eframe::egui::StrokeKind::Outside,
    );
    // Кольцо клавиатурного фокуса: карточка обходится с клавиатуры как обычный контрол.
    // Доступного имени у карточки пока нет: имя и идентификатор источника придут на шаге 12.
    draw_focus_ring(ui, rect, 4.0, state, config);
    let added = eframe::egui::Rect::from_min_max(
        Pos2::new(rect.left() + 4.0, rect.top() + 4.0),
        Pos2::new(rect.left() + 48.0, rect.top() + 18.0),
    );
    painter.rect_filled(added, 3.0, Color32::from_black_alpha(180));
    painter.text(
        added.center(),
        Align2::CENTER_CENTER,
        "Added",
        FontId::proportional(9.0),
        Color32::from_rgb(232, 234, 237),
    );
    let badge = eframe::egui::Rect::from_min_max(
        Pos2::new(rect.right() - 46.0, rect.top() + 4.0),
        Pos2::new(rect.right() - 4.0, rect.top() + 18.0),
    );
    // Заливаем бейдж полупрозрачным чёрным.
    painter.rect_filled(badge, 3.0, Color32::from_black_alpha(200));
    // Рисуем текст длительности по центру бейджа.
    painter.text(
        // Центр бейджа для текста.
        badge.center(),
        // Якорим текст по центру.
        Align2::CENTER_CENTER,
        // Копируем подпись длительности.
        duration,
        // Мелкий шрифт 10 пунктов.
        FontId::proportional(10.0),
        // Светлый текст бейджа.
        Color32::from_rgb(232, 234, 237),
    );
    // Возвращаем отклик для обработки клика вызывателем.
    response
}
