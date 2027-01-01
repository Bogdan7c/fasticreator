//! Настройки вырезанного предмета: какой у него край и как идёт счёт.
use super::{
    masks::MaskRequest,
    rows::{Edits, RIGHT_MARGIN, TALL_ROW_HEIGHT, label_column},
};
use crate::widgets::deed::{self, LeadsTo as _};
use crate::{
    config::AppConfig,
    editor::EditorCommand,
    model::{
        ids::ClipId,
        mask::{Mask, MaskObject, ObjectEdge},
        project::MaskEdit,
    },
    state::object_search::{CutoutView, CutoutsView},
    widgets::{
        button::{ButtonLook, labelled_button},
        control::Availability,
        segmented::{self, segmented},
    },
};
use egui::{Align, Layout, Ui, Vec2};

const EDGE_HINT: &str =
    "Hard: objects and silhouettes. Soft: people. Hair: hair, fur and branches.";

/// Ручки вырезанного предмета. У остальных масок не рисует ничего.
pub(super) fn object_rows(
    ui: &mut Ui,
    config: &AppConfig,
    clip: ClipId,
    mask: &Mask,
    view: &CutoutsView,
    availability: Availability,
    edits: &mut Edits,
) {
    let Some(object) = mask.object() else {
        return;
    };
    let mut edge = object.edge;
    let size = Vec2::new(ui.available_width(), segmented::HEIGHT);
    let row = ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |row| {
        label_column(row, "Edge", config);
        let width = (row.available_width() - RIGHT_MARGIN).max(0.0);
        row.allocate_ui(Vec2::new(width, segmented::HEIGHT), |place| {
            if !availability.is_enabled() {
                place.disable();
            }
            let choices = ObjectEdge::ALL.map(|edge| (edge, edge.label()));
            deed::leading(place, &["mask.show_object"], |place| {
                segmented(place, &choices, &mut edge, config)
            });
        });
    });
    row.response.on_hover_text(EDGE_HINT);
    if edge != object.edge {
        let object = MaskObject {
            edge,
            ..object.clone()
        };
        let edit = MaskEdit::Object {
            mask: mask.id(),
            object,
        };
        edits
            .commands
            .push(EditorCommand::EditClipMask { clip, edit });
    }
    progress_row(ui, config, mask, view, edits);
}

/// Как идёт счёт. `None` — считать нечего или нужно решение человека, тогда у него своя строка.
pub(super) fn progress_note(mask: &Mask, view: &CutoutsView) -> Option<String> {
    match view.masks.get(&mask.id())? {
        CutoutView::Working(share) => Some(format!("Cutting out… {:.0}%", (share * 100.0).floor())),
        CutoutView::Paused => Some("Continues after the export".to_owned()),
        CutoutView::Ready | CutoutView::Waiting | CutoutView::Failed(_) => None,
    }
}

/// Счёт встал и ждёт человека.
pub(super) fn progress_row(
    ui: &mut Ui,
    config: &AppConfig,
    mask: &Mask,
    view: &CutoutsView,
    edits: &mut Edits,
) {
    let secondary = config.theme.text_secondary;
    let button = |ui: &mut Ui, label| {
        let ready = Availability::enabled();
        labelled_button(ui, None, label, ButtonLook::Raised, ready, config)
            .leads_to(&["masks.cut_out"])
            .clicked()
    };
    match view.masks.get(&mask.id()) {
        // О ходе счёта говорит строка с кистями: отдельная сдвигала бы их под мышью после каждого мазка.
        None | Some(CutoutView::Ready | CutoutView::Working(_) | CutoutView::Paused) => {}
        Some(CutoutView::Waiting) => {
            let size = Vec2::new(ui.available_width(), TALL_ROW_HEIGHT);
            ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |row| {
                if button(row, "Cut out") {
                    edits.mask = Some(MaskRequest::CutOut(mask.id()));
                }
            });
        }
        Some(CutoutView::Failed(reason)) => {
            ui.colored_label(secondary, reason);
            if button(ui, "Try again") {
                edits.mask = Some(MaskRequest::CutOut(mask.id()));
            }
        }
    }
}
