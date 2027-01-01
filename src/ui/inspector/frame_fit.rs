//! Как клип стоит в показанном формате кадра: посадка, видимость и предмет, за которым едет кадр.
use super::{
    columns::label_width,
    place::spot_grid,
    rows::{Edits, combo_row, label_column},
    sections::SWITCH_INSET,
    selection_view::InspectorSelection,
};
use crate::widgets::deed;
use crate::{
    config::AppConfig,
    editor::EditorCommand,
    model::{
        frame_place::{Fit, PlacePart},
        ids::ClipId,
        project::{Clip, FrameEdit, FrameFormat, HandCare},
    },
    widgets::{
        chrome::toggle_switch_with,
        control::{Availability, Selection},
        menu::{MENU_WIDTH, menu_header, menu_marked_row, menu_row, menu_separator},
    },
    workspace::KeepCare,
};
use egui::{Rect, Sense, Ui, Vec2};

/// Правка, которая возвращает место клипов к посчитанному. `None` — показан основной кадр.
pub(super) fn forget_place(
    selection: &InspectorSelection<'_>,
    parts: &[PlacePart],
) -> Option<EditorCommand> {
    let format = selection.document().worn_format()?.id();
    Some(EditorCommand::Frames(FrameEdit::Forget {
        format,
        clips: selection.clips().map(Clip::id).collect(),
        parts: parts.to_vec(),
    }))
}

pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    care: KeepCare,
    availability: Availability,
    edits: &mut Edits,
) {
    let Some(format) = selection.document().worn_format() else {
        return;
    };
    fit_row(ui, config, selection, format, care, availability, edits);
    shown_row(ui, config, selection, format, availability, edits);
}

fn fit_row(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    format: &FrameFormat,
    care: KeepCare,
    availability: Availability,
    edits: &mut Edits,
) {
    let fits = selection.clips().map(|clip| {
        let own = clip.frames().own(format.id());
        own.map_or(Fit::Auto, |own| own.fit)
    });
    let fits: Vec<Fit> = fits.collect();
    let current = fits
        .first()
        .copied()
        .filter(|first| fits.iter().all(|fit| fit == first));
    let label = match current {
        None => "Mixed",
        Some(Fit::Auto) => "Auto",
        Some(Fit::Fill) => "Fill frame",
        Some(Fit::Whole) => "Show whole",
        Some(Fit::Hold(spot)) => spot.label(),
    };
    let document = selection.document();
    let mut chosen = None;
    let mut kept = None;
    let row = deed::leading(ui, &["format.fit", "format.forget", "knob.record"], |ui| {
        combo_row(ui, config, "Stands", label, availability, |menu| {
            menu.set_min_width(MENU_WIDTH);
            let rows = [
                (Fit::Auto, "Auto"),
                (Fit::Fill, "Fill frame"),
                (Fit::Whole, "Show whole"),
            ];
            for (fit, label) in rows {
                if menu_marked_row(menu, label, current == Some(fit), config).clicked() {
                    chosen = Some(fit);
                }
            }
            if let Some(clip) = selection.single_clip() {
                let objects = document.objects_to_keep(clip.id());
                if !objects.is_empty() {
                    menu_separator(menu, config);
                    menu_header(menu, "Keep in frame", config);
                }
                for (object, name) in objects {
                    if menu_row(menu, name, config).clicked() {
                        kept = document
                            .take_keeping(clip.id(), object, care.looseness, selection.knowledge())
                            .map(|take| (clip.id(), take));
                    }
                }
            }
            menu_separator(menu, config);
            menu_header(menu, "Hold to", config);
            let spot = match current {
                Some(Fit::Hold(spot)) => Some(spot),
                _ => None,
            };
            chosen = chosen.or(spot_grid(menu, config, "Hold to", spot).map(Fit::Hold));
            if chosen.is_some() || kept.is_some() {
                menu.close();
            }
        })
    });
    if let Some(fit) = chosen {
        let clips: Vec<ClipId> = selection.clips().map(Clip::id).collect();
        let edit = FrameEdit::Fit {
            format: format.id(),
            clips,
            fit,
        };
        edits.commands.push(EditorCommand::Frames(edit));
    }
    if let Some((clip, take)) = kept {
        edits.commands.push(EditorCommand::RecordClipKnobs {
            clip,
            takes: vec![take],
            care: HandCare {
                smoothing: care.smoothing,
                looseness: care.looseness,
            },
        });
    }
    let width = label_width(ui, ui.available_width(), config);
    let name = Rect::from_min_size(row.min, Vec2::new(width, row.height()));
    ui.interact(name, ui.make_persistent_id("frame-fit"), Sense::hover())
        .on_hover_text(format!(
            "How the clip stands in {}. Auto fills the frame with footage and keeps titles by their edge",
            format.name()
        ));
}

fn shown_row(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    format: &FrameFormat,
    availability: Availability,
    edits: &mut Edits,
) {
    let is_shown = selection.clips().all(Clip::enabled);
    let label = format!("Show in {}", format.name());
    ui.horizontal(|row| {
        label_column(row, &label, config);
        row.add_space(SWITCH_INSET);
        let state = Selection::of(is_shown);
        if deed::leading(row, &["clip.set_enabled"], |row| {
            toggle_switch_with(row, state, &label, availability, config)
        })
        .clicked()
        {
            edits.commands.push(EditorCommand::SetClipsEnabled {
                clips: selection.clips().map(Clip::id).collect(),
                enabled: !is_shown,
                // Звук у форматов общий: прячется только картинка.
                links: crate::model::project::LinkPolicy::IgnoreLinks,
            });
        }
    });
}
