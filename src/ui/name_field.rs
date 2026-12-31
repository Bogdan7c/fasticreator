//! Поле имени во всплывающем окне: так называют стиль титра или набор настроек.
use crate::widgets::keyboard::take_keyboard;
use crate::{
    config::AppConfig,
    theme::shape::BUTTON_HEIGHT,
    widgets::{
        button::{ButtonLook, labelled_button},
        control::Availability,
    },
};
use egui::{Id, Key, Response, TextEdit, Ui};

const NAME_WIDTH: f32 = 180.0;

pub(crate) struct NameField {
    pub(crate) field: Response,
    /// Имя подтвердили кнопкой или клавишей Enter. Пустым оно не бывает.
    pub(crate) entered: Option<String>,
}

/// Поле имени с этой подсказкой в этом окне.
fn field_id(ui: &Ui, hint: &str) -> Id {
    ui.id().with(hint)
}

/// Отдаёт клавиатуру полю, которое нарисуют в следующем кадре: так набранное сразу после щелчка не достаётся сочетаниям окна.
pub(crate) fn open(ui: &Ui, hint: &str) {
    take_keyboard(ui.ctx(), field_id(ui, hint));
}

/// `opener` — кнопка, которая открыла окно: каждый раз имя начинают с чистого листа.
pub(crate) fn show(ui: &mut Ui, opener: &Response, hint: &str, config: &AppConfig) -> NameField {
    let id = field_id(ui, hint);
    let mut name = if opener.clicked() {
        String::new()
    } else {
        let kept = ui.data(|kept| kept.get_temp::<String>(id));
        kept.unwrap_or_default()
    };
    let shown = ui.horizontal(|row| {
        // Поле ниже кнопки: без общей высоты строки оно прижалось бы к верху.
        row.set_min_height(BUTTON_HEIGHT);
        let line = TextEdit::singleline(&mut name).id(id).hint_text(hint);
        let field = row.add(line.desired_width(NAME_WIDTH));
        let is_confirmed = field.lost_focus() && row.input(|input| input.key_pressed(Key::Enter));
        let availability = if name.trim().is_empty() {
            Availability::disabled("Type a name first.")
        } else {
            Availability::enabled()
        };
        let look = ButtonLook::Contrast;
        let save = labelled_button(row, None, "Save", look, availability, config);
        let is_confirmed = (save.clicked() || is_confirmed) && availability.is_enabled();
        NameField {
            field,
            entered: is_confirmed.then(|| name.clone()),
        }
    });
    ui.data_mut(|kept| kept.insert_temp(id, name));
    shown.inner
}
