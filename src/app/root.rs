//! Корень редактора, независимый от жизненного цикла оконного host.
//!
//! `build_ui_state` оборачивает callback рамкой с отступом 8 points. Поэтому
//! bounds берём у viewport, а не у переданного harness Ui. Отдельный стабильный
//! ID избегает повторной регистрации корня, уже созданного `Context::run_ui`.

use egui::{Context, Id, LayerId, Ui, UiBuilder};

pub(super) fn show(context: &Context, compose: impl FnOnce(&mut Ui)) {
    let mut root = Ui::new(
        context.clone(),
        Id::new((context.viewport_id(), "fasticreator_editor_root")),
        UiBuilder::new()
            .layer_id(LayerId::background())
            .max_rect(context.viewport_rect()),
    );
    compose(&mut root);
}
