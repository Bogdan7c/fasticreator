//! Полоса над линейкой открытой графики: какие её части идут с одной скоростью у копий любой длины, а
//! какая ждёт.
use super::{TimelineAction, end_marks::EndMarks};
use crate::widgets::deed::Onward;
use crate::{
    config::AppConfig,
    editor::{CompoundEdit, EditorCommand},
    model::{
        ids::CompoundId,
        media::MediaKind,
        project::{EndLengths, Project, SequenceId},
        time::Time,
    },
    timeline::{layout::TimelineFrame, view::TimelineView},
    widgets::control::Availability,
};
use egui::{Align2, FontId, Rect, Ui};

const HEIGHT: f32 = 20.0;
const FONT_SIZE: f32 = 11.0;
/// Подпись не липнет к краям своей части.
const LABEL_MARGIN: f32 = 8.0;
const HINT: &str = "The hatched parts keep their speed in copies of any length. The part between them waits. \
     Double-click: find it by what is inside.";

/// Открытая графика, у копий которой бывает своя длина.
fn stretchable(document: &Project) -> Option<CompoundId> {
    let SequenceId::Compound(open) = document.open_sequence() else {
        return None;
    };
    let has_sound = document.compound(open)?.streams().has(MediaKind::Audio);
    (!has_sound && document.is_graphic(open)).then_some(open)
}

pub(super) fn height(document: &Project) -> f32 {
    stretchable(document).map_or(0.0, |_| HEIGHT)
}

pub(super) fn show(
    ui: &Ui,
    area: Rect,
    (frame, view): (TimelineFrame, TimelineView),
    document: &Project,
    config: &AppConfig,
    actions: &mut Vec<TimelineAction>,
) {
    let Some(compound) = stretchable(document) else {
        return;
    };
    let length = document.content_duration();
    // Без покоя внутри копия длиннее ждёт на последнем кадре: обе отметки стоят в конце.
    let still_end = EndLengths {
        entrance: length,
        exit: Time::ZERO,
    };
    let marks = EndMarks {
        leads_to: "graphic.set_ends",
        id: ui.make_persistent_id(("graphic-end-mark", compound.value())),
        frame,
        view,
        start: Time::ZERO,
        length,
        ends: document.graphic_ends(compound).unwrap_or(still_end),
        rate: document.settings().frame_rate(),
        availability: Availability::enabled(),
        hint: HINT,
        config,
    };
    let area = area.with_min_x(frame.clips().left());
    marks.shade(ui, area);
    let (entrance, exit) = (marks.x_of(marks.ends.entrance), marks.x_of(marks.exit_at()));
    let (start, end) = (marks.x_of(Time::ZERO), marks.x_of(length));
    for (label, from, to) in [
        ("In: as is", start, entrance),
        ("Waits in longer copies", entrance, exit),
        ("Out: as is", exit, end),
    ] {
        let place =
            Rect::from_x_y_ranges(from.max(area.left())..=to.min(area.right()), area.y_range());
        let font = FontId::proportional(FONT_SIZE);
        let color = config.theme.text_secondary;
        let text = ui.painter().layout_no_wrap(label.to_owned(), font, color);
        if place.width() >= text.size().x + LABEL_MARGIN * 2.0 {
            let corner = Align2::CENTER_CENTER
                .anchor_size(place.center(), text.size())
                .min;
            ui.painter_at(area).galley(corner, text, color);
        }
    }
    let command = |ends| EditorCommand::Compound(CompoundEdit::SetEnds { compound, ends });
    let onward = Onward::from_here(ui);
    marks.show(ui, area, area.center().y, command, actions);
    onward.belongs_to(ui, [protocol::ObjectId::Compound(compound.value())]);
}
