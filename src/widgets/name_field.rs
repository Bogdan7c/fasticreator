//! Имя, которое правят там, где оно показано: двойным щелчком или из меню по правому щелчку.
//!
//! Виджет не владеет именем и не меняет документ: он отдаёт набранное, а что с ним делать, решает панель. Набираемое
//! живёт в памяти egui по номеру виджета, как черновик числового поля.
use crate::{
    config::AppConfig,
    theme::shape::SMALL_RADIUS,
    widgets::{
        control::Availability,
        menu::{MENU_WIDTH, menu_row},
        number_field::{FIELD_HEIGHT, select_all},
    },
};
use egui::{
    FontId, Id, Key, Popup, PopupCloseBehavior, Pos2, Sense, TextEdit, Ui, Vec2, WidgetInfo,
    WidgetType,
    text::{LayoutJob, TextWrapping},
};

const NAME_SIZE: f32 = 12.0;
/// Воздух слева и справа от имени.
const INSET: f32 = 6.0;

/// Какое имя показать и где помнить набор.
pub struct NameSpec<'a> {
    /// Свой у каждого владельца имени: недобранное не достаётся другому.
    pub id: Id,
    pub name: &'a str,
    /// Доступное имя виджета и поля набора, например "Pattern name".
    pub label: &'static str,
    /// Шире не становится: лишнее закрывает многоточие.
    pub width: f32,
}

/// Показывает имя и отдаёт новое, когда человек его подтвердил. `more` — что ещё лежит в меню под "Rename".
///
/// Пустое и прежнее имя не отдаются: это отказ от правки, а не правка.
pub fn editable_name(
    ui: &mut Ui,
    spec: &NameSpec<'_>,
    availability: Availability,
    config: &AppConfig,
    more: impl FnOnce(&mut Ui),
) -> Option<String> {
    let typed = ui.data(|kept| kept.get_temp::<String>(spec.id));
    match typed {
        Some(text) if availability.is_enabled() => type_name(ui, spec, text),
        _ => {
            show_name(ui, spec, availability, config, more);
            None
        }
    }
}

fn start_typing(ui: &Ui, spec: &NameSpec<'_>) {
    let name = spec.name.to_owned();
    ui.data_mut(|kept| kept.insert_temp(spec.id, name));
}

fn show_name(
    ui: &mut Ui,
    spec: &NameSpec<'_>,
    availability: Availability,
    config: &AppConfig,
    more: impl FnOnce(&mut Ui),
) {
    let theme = &config.theme;
    let ink = if availability.is_enabled() {
        theme.text_primary
    } else {
        theme.text_secondary
    };
    let font = FontId::proportional(NAME_SIZE);
    let mut line = LayoutJob::simple_singleline(spec.name.to_owned(), font, ink);
    line.wrap = TextWrapping::truncate_at_width((spec.width - 2.0 * INSET).max(0.0));
    let line = ui.painter().layout_job(line);
    let size = Vec2::new(line.size().x + 2.0 * INSET, FIELD_HEIGHT);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, SMALL_RADIUS, theme.surface_hover);
    }
    let corner = Pos2::new(rect.left() + INSET, rect.center().y - line.size().y / 2.0);
    ui.painter().galley(corner, line, ink);
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(WidgetType::Button, true, spec.label);
        info.current_text_value = Some(spec.name.to_owned());
        info
    });
    let response = response.on_hover_text(format!(
        "{}. Double-click to rename, right-click for more",
        spec.name
    ));
    if let Some(reason) = availability.reason() {
        response.on_hover_text(reason);
        return;
    }
    if response.double_clicked() {
        start_typing(ui, spec);
    }
    // Щелчок внутри меню его не закрывает: в нём могут быть поля.
    Popup::context_menu(&response)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(|menu| {
            menu.set_min_width(MENU_WIDTH);
            if menu_row(menu, "Rename", config).clicked() {
                start_typing(menu, spec);
                menu.close();
            }
            more(menu);
        });
}

fn type_name(ui: &mut Ui, spec: &NameSpec<'_>, mut text: String) -> Option<String> {
    let id = spec.id.with("typing");
    let is_new = ui.ctx().memory(|memory| !memory.had_focus_last_frame(id));
    let line = TextEdit::singleline(&mut text)
        .id(id)
        .font(FontId::proportional(NAME_SIZE))
        .desired_width(spec.width);
    let field = ui.add(line);
    field.widget_info(|| WidgetInfo::labeled(WidgetType::TextEdit, true, spec.label));
    if field.lost_focus() {
        ui.data_mut(|kept| kept.remove::<String>(spec.id));
        let is_cancelled = ui.input(|input| input.key_pressed(Key::Escape));
        let name = text.trim();
        let is_new_name = !is_cancelled && !name.is_empty() && name != spec.name;
        return is_new_name.then(|| name.to_owned());
    }
    if is_new {
        field.request_focus();
        // Набранное сразу заменяет прежнее имя.
        select_all(ui, id, &text);
    }
    ui.data_mut(|kept| kept.insert_temp(spec.id, text));
    None
}
