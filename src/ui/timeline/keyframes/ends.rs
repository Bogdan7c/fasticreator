//! Защищённые края: штриховка там, где ключи держатся за край клипа, и отметки, которые тянут.
use super::{GRIP, LaneContext};
use crate::{
    editor::EditorCommand,
    model::{
        project::{Clip, ClipEnds, EndLengths, EndMarks as KeptBy},
        time::Time,
    },
    ui::timeline::{
        TimelineAction,
        end_marks::{EndMarks, TAB},
    },
    widgets::control::Availability,
};
use egui::{Rect, Ui};

const LOCKED: &str = "Unlock the track to move the marks.";
const HINT: &str = "Keyframes in the hatched part keep their speed when the clip changes its length. \
     Double-click: find it by the keyframes.";

/// Просили ли этот клип держать края.
pub(super) fn is_asked(clip: &Clip) -> bool {
    matches!(clip.ends(), ClipEnds::Kept(_))
}

/// Другое положение переключателя.
pub(super) fn switched(clip: &Clip, is_on: bool) -> ClipEnds {
    if is_on {
        return ClipEnds::Loose;
    }
    if clip.ends_by_keys().is_some() {
        return ClipEnds::Kept(KeptBy::Auto);
    }
    // Спокойной середины у ключей нет: отметки встают по четвертям, дальше их ведёт рука.
    let quarter = Time::from_ticks(clip.duration().ticks() / 4);
    ClipEnds::Kept(KeptBy::Placed(EndLengths {
        entrance: quarter,
        exit: quarter,
    }))
}

/// Отметки этого клипа. `None` — держать нечего.
fn marks<'a>(ui: &Ui, context: &LaneContext<'a>) -> Option<EndMarks<'a>> {
    let clip = context.clip;
    Some(EndMarks {
        leads_to: "clip.set_ends",
        id: ui.make_persistent_id(("clip-end-mark", clip.id().value())),
        frame: context.frame,
        view: context.view,
        start: clip.start(),
        length: clip.duration(),
        ends: context.ends?,
        rate: context.rate,
        availability: if context.locked {
            Availability::disabled(LOCKED)
        } else {
            Availability::enabled()
        },
        hint: HINT,
        config: context.config,
    })
}

/// Штриховка краёв. Рисуется под кривыми и ключами. `area` — место ключей без столбца названий.
pub(super) fn shade(ui: &Ui, area: Rect, context: &LaneContext<'_>) {
    if let Some(marks) = marks(ui, context) {
        marks.shade(ui, area);
    }
}

/// Отметки, которые тянут. Ушки стоят у нижнего края: сверху их закрывали бы ромбы первого ряда.
pub(super) fn show(
    ui: &Ui,
    area: Rect,
    actions: &mut Vec<TimelineAction>,
    context: &LaneContext<'_>,
) {
    let clip = context.clip.id();
    if let Some(marks) = marks(ui, context) {
        let command = |lengths: Option<EndLengths>| EditorCommand::SetClipEnds {
            clip,
            ends: ClipEnds::Kept(lengths.map_or(KeptBy::Auto, KeptBy::Placed)),
        };
        let tab_y = area.bottom() - GRIP - TAB.y / 2.0;
        marks.show(ui, area, tab_y, command, actions);
    }
}
