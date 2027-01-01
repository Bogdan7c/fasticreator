//! Как управление называют вслух, когда подпись у него своя, отдельная: слева в строке. Без этого и чтец экрана, и программа видят безымянный список.
use super::drawn::{self, Mark};
use egui::{Ui, accesskit::Role};

/// Рисует управления строки с подписью `label`. Кто назвался сам, остаётся со своим именем. Если сама подпись нарисована на экране, управление
/// ссылается на неё: для чтеца это одна вещь, а не две одноимённые.
pub fn called<Drawn>(ui: &mut Ui, label: &str, draw: impl FnOnce(&mut Ui) -> Drawn) -> Drawn {
    let before = Mark::now(ui.ctx());
    let drawn = draw(ui);
    if let Some(before) = before {
        let written = drawn::label(ui.ctx(), label);
        before.each_new(ui.ctx(), |node| {
            let is_nameless = node.label().is_none_or(str::is_empty);
            if is_nameless && node.labelled_by().is_empty() && needs_label(node.role()) {
                match written {
                    Some(written) => node.push_labelled_by(written),
                    None => node.set_label(label),
                }
            }
        });
    }
    drawn
}

/// Виды, которые сами по себе показывают только значение.
const fn needs_label(role: Role) -> bool {
    matches!(
        role,
        Role::ComboBox
            | Role::TextInput
            | Role::MultilineTextInput
            | Role::ColorWell
            | Role::SpinButton
            | Role::Slider
    )
}
