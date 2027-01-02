//! Маленькое поле имени маркера: переименование и удаление прямо у его линии.
//!
//! Маркер — лёгкая пометка на линейке, поэтому и работа с ним лёгкая: двойной клик открывает
//! поле имени у самой линии, Enter сохраняет имя, Escape закрывает без изменений.
//!
//! Модуль не меняет документ: он возвращает намерения панели таймлайна. Черновик имени живёт
//! в памяти egui (`ui.data_mut`), а не в состоянии интерфейса: это временный текст ввода,
//! а не часть модели приложения.

// Импортируем область, поле ввода и прямоугольник: поле рисуется у линии маркера.
use crate::widgets::deed::{self, LeadsTo as _, Onward};
use crate::widgets::spoken;
use egui::{Area, Key, Order, TextEdit, Ui, Vec2};

// Импортируем конфиг: размеры и цвета поля берутся из него.
use crate::config::AppConfig;
// Импортируем действия интерфейса: имя и удаление уходят командами документа.
use crate::editor::{EditorAction, EditorCommand};
// Импортируем маркер проекта: у него читается текущее имя.
use crate::model::marker::Marker;
// Импортируем состояние интерфейса: открытое поле живёт в состоянии маркеров.
use crate::state::UiState;
// Импортируем области панели: по ним считается место поля.
use crate::timeline::layout::TimelineFrame;
// Импортируем видимое окно времени: по нему считается координата маркера.
use crate::timeline::view::TimelineView;
// Импортируем намерения панели таймлайна.
use crate::ui::timeline::TimelineAction;
// Импортируем рамку всплывающей панели: поле выглядит как меню окна.
// Импортируем рисованную кнопку кнопку тулбара: ею удаляется маркер.
use crate::ui::timeline::toolbar::toolbar_button;
// Импортируем отметку и доступность кнопки: удаление всегда доступно.
use crate::widgets::control::{Availability, Selection};
// Импортируем рисованный значок корзины таймлайна.
use crate::widgets::timeline_icons::TimelineIconKind;
// Импортируем тексты поля: подсказка имени и подпись кнопки удаления.
use crate::ui::notices;

// Ширина поля имени маркера: имя ограничено 64 символами, ширина выбрана по этой длине.
const EDITOR_WIDTH_PX: f32 = 190.0;
// Высота поля имени маркера.
const EDITOR_HEIGHT_PX: f32 = 26.0;
// Отступ поля от линии маркера по вертикали.
const EDITOR_OFFSET_PX: f32 = 2.0;
// Ключ черновика имени в памяти egui.
const DRAFT_KEY: &str = "timeline_marker_name_draft";

// Рисуем поле имени маркера, если оно открыто.
//
// Возвращаем намерения панели: переименование, удаление и закрытие поля.
pub fn show(
    // Место отрисовки: панель таймлайна.
    ui: &mut Ui,
    // Области кадра: по ним считается место поля.
    frame: TimelineFrame,
    // Видимое окно времени: по нему считается координата маркера.
    view: TimelineView,
    // Маркеры проекта: у выбранного маркера читается текущее имя.
    markers: &[Marker],
    // Состояние интерфейса: открытое поле живёт в состоянии маркеров.
    state: &mut UiState,
    // Конфиг с размерами и цветами.
    config: &AppConfig,
) -> Vec<TimelineAction> {
    // Намерения кадра: панель применяет их тем же маршрутом, что и другие правки.
    let mut actions: Vec<TimelineAction> = Vec::new();
    // Поле рисуется только для открытого маркера.
    let Some(marker_id) = state.marker.editor() else {
        // Поля нет: рисовать нечего.
        return actions;
    };
    // Маркер мог исчезнуть: тогда поле закрывается само.
    let Some(marker) = markers.iter().find(|marker| marker.id() == marker_id) else {
        // Маркера больше нет: закрываем поле.
        state.marker.close_editor();
        // Намерений нет.
        return actions;
    };
    // Полоса времени линейки: от неё отсчитывается координата линии маркера.
    let ruler_clips = frame.ruler_clips();
    // Горизонтальная координата линии маркера в экранных точках.
    let marker_x = ruler_clips.min.x + view.x_for_time(marker.at());
    // Место поля: над линейкой, остриём у линии маркера.
    let anchor = egui::Pos2::new(
        marker_x,
        ruler_clips.top() - EDITOR_HEIGHT_PX - EDITOR_OFFSET_PX,
    );
    // Черновик имени живёт в памяти egui: это временный текст ввода, а не состояние приложения.
    let draft_id = ui.make_persistent_id((DRAFT_KEY, marker_id));
    // Черновик читается вместе с признаком первого кадра: по нему поле забирает фокус.
    let stored = ui.data_mut(|data| data.get_temp::<String>(draft_id));
    // Первый кадр поля: черновика ещё нет, значит поле только что открылось.
    let first_frame = stored.is_none();
    // Начинаем с текущего имени маркера: правка начинается с того, что видно.
    let mut draft = stored.unwrap_or_else(|| marker.name().unwrap_or_default().to_string());
    // Рисуем поле поверх панели: оно не должно участвовать в раскладке таймлайна.
    let mut closed = false;
    // Кнопка удаления маркера: она стоит рядом с полем имени.
    let mut delete = false;
    // Итог ввода за кадр: подтверждено, отменено или продолжается.
    let mut committed = false;
    // Область поля: она висит поверх панели и не занимает места в раскладке.
    let onward = Onward::from_here(ui);
    Area::new(ui.make_persistent_id(("timeline_marker_editor", marker_id)))
        // Порядок выше панели: поле рисуется поверх линейки и дорожек.
        .order(Order::Foreground)
        // Место области: у линии маркера.
        .fixed_pos(anchor)
        .show(ui.ctx(), |ui| {
            // Оформление поля повторяет всплывающие панели окна.
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                // Строка поля: имя и кнопка удаления.
                ui.horizontal(|ui| {
                    // Поле имени: ввод текста с подтверждением по Enter.
                    let field = spoken::called(ui, notices::MARKER_NAME_HINT, |ui| {
                        ui.add_sized(
                            // Размер поля ввода.
                            Vec2::new(EDITOR_WIDTH_PX, EDITOR_HEIGHT_PX - 8.0),
                            // Стоковый ввод текста внутри оформления окна.
                            TextEdit::singleline(&mut draft)
                                // Подпись для программы чтения с экрана.
                                .hint_text(notices::MARKER_NAME_HINT),
                        )
                    });
                    let response = field.leads_to(&["marker.rename"]);
                    // Автофокус: поле открылось по двойному клику, набор идёт сразу.
                    if first_frame {
                        // Просим фокус в первом же кадре: иначе пользователю нужен лишний клик.
                        response.request_focus();
                    }
                    // Enter подтверждает ввод: он приходит и в кадре потери фокуса, и до неё.
                    let typing = response.has_focus() || response.lost_focus();
                    if typing && ui.input(|input| input.key_pressed(Key::Enter)) {
                        // Имя подтверждено.
                        committed = true;
                    }
                    // Escape закрывает поле без изменений.
                    if ui.input(|input| input.key_pressed(Key::Escape)) {
                        // Поле закрывается, документ не меняется.
                        closed = true;
                    }
                    // Кнопка удаления маркера рядом с полем имени: тот же значок, что у клипа.
                    if deed::leading(ui, &["marker.delete"], |ui| {
                        toolbar_button(
                            ui,
                            TimelineIconKind::Delete,
                            notices::DELETE_MARKER,
                            Selection::Normal,
                            Availability::enabled(),
                            config,
                        )
                    }) {
                        // Маркер удаляется с линейки.
                        delete = true;
                    }
                });
            });
        });
    onward.belongs_to(ui, [protocol::ObjectId::Marker(marker_id.value())]);
    // Подтверждение ввода отправляет команду переименования.
    if committed {
        // Команда несёт новое имя: пустая строка стирает подпись.
        actions.push(TimelineAction::Document(EditorAction::Command(
            EditorCommand::RenameMarker {
                // Маркер, чью подпись меняют.
                marker: marker_id,
                // Новое имя целиком: нормализует его документ.
                name: draft.clone(),
            },
        )));
        // Поле закрывается после подтверждения.
        closed = true;
    }
    // Удаление маркера — отдельная команда документа.
    if delete {
        // Команда удаления уходит владельцу документа.
        actions.push(TimelineAction::Document(EditorAction::Command(
            EditorCommand::DeleteMarker {
                // Маркер, который удаляют.
                marker: marker_id,
            },
        )));
        // Поле закрывается вместе с маркером.
        closed = true;
    }
    // Закрытие поля убирает и черновик: следующее открытие начнётся с настоящего имени.
    if closed {
        // Поле ввода больше не нужно.
        state.marker.close_editor();
        // Черновик имени забывается.
        ui.data_mut(|data| data.remove::<String>(draft_id));
    } else {
        // Запоминаем черновик до следующего кадра: набор продолжается.
        ui.data_mut(|data| data.insert_temp(draft_id, draft));
    }
    // Отдаём намерения кадра.
    actions
}
