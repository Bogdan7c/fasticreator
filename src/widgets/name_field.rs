//! Имя, которое правят там, где оно показано: двойным щелчком или из меню по правому щелчку.
//!
//! Виджет не владеет именем и не меняет документ: он отдаёт набранное, а что с ним делать, решает панель. Набираемое
//! живёт в памяти egui по номеру виджета, как черновик числового поля, и помнит имя, с которого набор начали: чужую правку
//! набор не затирает. Черновик живёт, пока поле рисуют и его можно править: пропал хозяин — пропал и он.
use crate::widgets::clicks::Clicks as _;
use crate::{
    config::AppConfig,
    theme::shape::SMALL_RADIUS,
    widgets::{
        control::Availability,
        keyboard::take_keyboard,
        menu::{MENU_WIDTH, menu_row},
        number_field::{FIELD_HEIGHT, select_all},
    },
};
use egui::{
    FontId, Id, Key, Popup, PopupCloseBehavior, Pos2, Sense, TextEdit, Ui, Vec2, WidgetInfo,
    WidgetType,
    text::{LayoutJob, TextWrapping},
    text_edit::TextEditState,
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

/// Чем кончился кадр поля имени.
#[must_use]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NameEdit {
    /// Имя прежнее: не набирают, ещё набирают или набирать отказались.
    Kept,
    /// Человек подтвердил новое имя.
    Renamed(String),
    /// Пока набирали, имя сменил кто-то другой: набранное отброшено, об этом надо сказать.
    Overtaken,
}

/// Незаконченный набор.
#[derive(Debug, Clone, Default)]
struct Draft {
    /// Имя, с которым поле открыли.
    original: String,
    text: String,
    /// Кадр, в котором поле было на экране последний раз.
    drawn_at: u64,
}

/// Показывает имя и отдаёт новое, когда человек его подтвердил. `more` — что ещё лежит в меню под "Rename".
///
/// Пустое и нетронутое имя не отдаются: это отказ от правки, а не правка.
pub fn editable_name(
    ui: &mut Ui,
    spec: &NameSpec<'_>,
    availability: Availability,
    config: &AppConfig,
    more: impl FnOnce(&mut Ui),
) -> NameEdit {
    let frame = ui.ctx().cumulative_frame_nr();
    let draft = ui.data_mut(|kept| kept.remove_temp::<Draft>(spec.id));
    // Поле пропадало с экрана или его заперли — набор кончился вместе с ним и фокус потом не заберёт.
    let draft = draft
        .filter(|draft| availability.is_enabled() && frame.saturating_sub(draft.drawn_at) <= 1);
    match draft {
        Some(draft) if draft.original == spec.name => type_name(ui, spec, draft),
        overtaken => {
            show_name(ui, spec, availability, config, more);
            // Ничего не набрали — терять нечего и сообщать не о чем.
            match overtaken.is_some_and(|draft| draft.text != draft.original) {
                true => NameEdit::Overtaken,
                false => NameEdit::Kept,
            }
        }
    }
}

fn typing_id(spec: &NameSpec<'_>) -> Id {
    spec.id.with("typing")
}

fn start_typing(ui: &Ui, spec: &NameSpec<'_>) {
    let draft = Draft {
        original: spec.name.to_owned(),
        text: spec.name.to_owned(),
        drawn_at: ui.ctx().cumulative_frame_nr(),
    };
    let id = typing_id(spec);
    ui.data_mut(|kept| {
        // Новый набор — с чистой историей: Ctrl+Z не вернёт набранное в прошлый раз.
        kept.remove::<TextEditState>(id);
        kept.insert_temp(spec.id, draft);
    });
    // Набранное сразу заменяет прежнее имя. Клавиатуру поле забирает уже сейчас, а нарисуют его в следующем кадре: иначе первые буквы
    // достались бы сочетаниям окна.
    select_all(ui.ctx(), id, spec.name);
    take_keyboard(ui.ctx(), id);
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
    if response.was_double_clicked() {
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

fn type_name(ui: &mut Ui, spec: &NameSpec<'_>, mut draft: Draft) -> NameEdit {
    let id = typing_id(spec);
    let line = TextEdit::singleline(&mut draft.text)
        .id(id)
        .font(FontId::proportional(NAME_SIZE))
        .desired_width(spec.width);
    let field = ui.add(line);
    field.widget_info(|| WidgetInfo::labeled(WidgetType::TextEdit, true, spec.label));
    if field.lost_focus() {
        let is_cancelled = ui.input(|input| input.key_pressed(Key::Escape));
        let name = draft.text.trim();
        let is_new_name = draft.text != draft.original && name != draft.original;
        return match !is_cancelled && !name.is_empty() && is_new_name {
            true => NameEdit::Renamed(name.to_owned()),
            false => NameEdit::Kept,
        };
    }
    draft.drawn_at = ui.ctx().cumulative_frame_nr();
    ui.data_mut(|kept| kept.insert_temp(spec.id, draft));
    NameEdit::Kept
}
