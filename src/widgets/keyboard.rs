//! Клавиатуру поле забирает тем же кадром, которым его открыли: нарисуют его только в следующем, а набранное между этим достаётся
//! уже ему, а не сочетаниям окна.
use egui::{Context, Id, accesskit::Role};

/// Отдаёт клавиатуру полю, которое нарисуют в следующем кадре.
pub fn take_keyboard(context: &Context, field: Id) {
    context.memory_mut(|memory| memory.request_focus(field));
    // Фокус на том, чего нет в дереве доступности, роняет его читателя. Узел заводят тут же, поле потом его дополнит.
    context.accesskit_node_builder(field, |node| node.set_role(Role::TextInput));
}
