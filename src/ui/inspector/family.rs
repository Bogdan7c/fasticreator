//! Кому клип принадлежит, что внутри группы и какой текст облегает плашка.
use super::{
    beside,
    rows::{Edits, TALL_ROW_HEIGHT, combo_row, label_column, section_header},
    selection_view::InspectorSelection,
};
use crate::widgets::deed::{self, LeadsTo as _};
use crate::{
    config::AppConfig,
    editor::{EditorCommand, FamilyEdit},
    engine::frames_when_wrapped,
    model::{
        ids::ClipId,
        project::{Clip, Project},
        shape::Shape,
    },
    ui::{editor_request::EditorActionRequest, notices::waits_in_circle_text},
    widgets::{
        control::Availability,
        menu::{menu_marked_row, menu_separator},
    },
};
use egui::{Align, Button, Layout, Ui, Vec2};

const NOTHING: &str = "Nothing";
const BY_HAND: &str = "Set by hand";
const FOLLOWS_OBJECT: &str = "It already follows an object";

/// Раздел «Group»: группа и её состав, родитель одного клипа, сбор нескольких.
pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    document: &Project,
    availability: Availability,
    edits: &mut Edits,
) {
    let Some(clip) = selection.single_clip() else {
        return show_gathering(ui, config, selection, availability, edits);
    };
    let parents = document.parents_for(clip.id());
    let has_parent = clip.belonging().is_some();
    let neighbours = document.neighbours_for(clip.id());
    let has_company = !parents.is_empty() || !neighbours.is_empty() || clip.beside().is_some();
    let circle = document.circle_around(document.tracks(), clip);
    if !clip.is_group() && !has_parent && !has_company && circle.is_none() {
        return;
    }
    if clip.is_group() {
        section_header(ui, config, "Inside", None, availability);
        let size = Vec2::new(ui.available_width(), TALL_ROW_HEIGHT);
        let middle = Layout::left_to_right(Align::Center);
        ui.allocate_ui_with_layout(size, middle, |row| {
            let inside = document.members_of(clip.id()).len();
            let count = if inside == 1 {
                "1 clip"
            } else {
                &format!("{inside} clips")
            };
            label_column(row, count, config);
            let ungroup = Button::new("Ungroup");
            if row
                .add_enabled(availability.is_enabled(), ungroup)
                .leads_to(&["group.release"])
                .clicked()
            {
                edits.request = Some(EditorActionRequest::UngroupSelection);
            }
        });
    } else {
        section_header(ui, config, "Group", None, availability);
    }
    if has_parent || !parents.is_empty() {
        parent_row(ui, config, selection, clip, &parents, availability, edits);
    }
    if clip.beside().is_some() || !neighbours.is_empty() {
        beside::show(
            ui,
            config,
            selection,
            clip,
            &neighbours,
            availability,
            edits,
        );
    }
    if let Some(circle) = circle {
        let names = circle.iter().filter_map(|id| document.clip(*id));
        let names: Vec<&str> = names.map(Clip::title).collect();
        ui.colored_label(config.theme.accent, waits_in_circle_text(&names));
    }
}

/// Несколько клипов сразу: собрать их вместе одной кнопкой.
fn show_gathering(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    let seen = selection.clips().filter(|clip| clip.has_place()).count();
    if seen < 2 {
        return;
    }
    section_header(ui, config, "Together", None, availability);
    ui.horizontal(|row| {
        for (label, hint, request) in [
            (
                "Group",
                "They move, grow and fade as one. Every part stays on the timeline",
                EditorActionRequest::GroupSelection,
            ),
            (
                "Make graphic",
                "Fold them into one clip. Double-click it to look inside",
                EditorActionRequest::CompoundSelection,
            ),
        ] {
            let button = row.add_enabled(availability.is_enabled(), Button::new(label));
            let button = button.leads_to(request.leads_to());
            if button.on_hover_text(hint).clicked() {
                edits.request = Some(request);
            }
        }
    });
    beside::show_lines(ui, config, selection, availability, edits);
}

fn parent_row(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    clip: &Clip,
    parents: &[&Clip],
    availability: Availability,
    edits: &mut Edits,
) {
    let own = clip.belonging().map(|own| own.pieces.as_slice());
    let is_own = |parent: &Clip| own.is_some_and(|pieces| pieces.contains(&parent.id()));
    let current =
        own.and_then(|pieces| pieces.iter().find_map(|id| selection.document().clip(*id)));
    let shown = current.map_or(NOTHING, Clip::title);
    let availability = if clip.follow().is_some() {
        Availability::disabled(FOLLOWS_OBJECT)
    } else {
        availability
    };
    let mut wanted: Option<Option<ClipId>> = None;
    deed::leading(ui, &["clip.set_parent"], |ui| {
        combo_row(ui, config, "Belongs to", shown, availability, |menu| {
            if menu_marked_row(menu, NOTHING, own.is_none(), config).clicked() {
                wanted = Some(None);
            }
            for parent in parents {
                // Клипы с одинаковыми именами не должны нажиматься вместе.
                menu.push_id(parent.id(), |menu| {
                    if menu_marked_row(menu, parent.title(), is_own(parent), config).clicked()
                        && !is_own(parent)
                    {
                        wanted = Some(Some(parent.id()));
                    }
                });
            }
        })
    });
    if let Some(parent) = wanted {
        edits
            .commands
            .push(EditorCommand::Family(FamilyEdit::SetParent {
                clip: clip.id(),
                parent,
                at: selection.playhead(),
            }));
    }
}

/// Строка «Size» прямоугольника, круга и выноски: своего размера фигура или по тексту.
pub(super) fn size_row(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    shape: &Shape,
    availability: Availability,
    edits: &mut Edits,
) {
    let Some(clip) = selection.single_clip() else {
        return;
    };
    let document = selection.document();
    let titles = document.titles_for(clip.id());
    if !shape.kind().holds_text() || titles.is_empty() && shape.wraps().is_empty() {
        return;
    }
    let is_wrapped = |title: &&&Clip| {
        let mut wraps = shape.wraps().iter();
        wraps.any(|pieces| pieces.contains(&title.id()))
    };
    let wrapped: Vec<&Clip> = titles.iter().filter(is_wrapped).copied().collect();
    let shown = match wrapped.is_empty() {
        true => BY_HAND.to_owned(),
        false => {
            let mut names: Vec<&str> = wrapped.iter().map(|title| title.title()).collect();
            // Половины разрезанного титра — одно имя.
            names.dedup();
            format!("Fits {}", names.join(" + "))
        }
    };
    let mut wanted: Option<Vec<ClipId>> = None;
    deed::leading(ui, &["plate.wrap"], |ui| {
        combo_row(ui, config, "Size", &shown, availability, |menu| {
            if menu_marked_row(menu, BY_HAND, wrapped.is_empty(), config).clicked() {
                wanted = Some(Vec::new());
            }
            menu_separator(menu, config);
            for title in &titles {
                let is_on = wrapped.iter().any(|known| known.id() == title.id());
                let label = format!("Fits {}", title.title());
                menu.push_id(title.id(), |menu| {
                    if menu_marked_row(menu, &label, is_on, config).clicked() {
                        let mut chosen: Vec<ClipId> =
                            wrapped.iter().map(|known| known.id()).collect();
                        if is_on {
                            chosen.retain(|known| *known != title.id());
                        } else {
                            chosen.push(title.id());
                        }
                        wanted = Some(chosen);
                    }
                });
            }
        })
    });
    let (Some(titles), at) = (wanted, selection.playhead()) else {
        return;
    };
    if let Some(frames) =
        frames_when_wrapped(document, clip.id(), &titles, at, selection.knowledge())
    {
        edits.commands.push(EditorCommand::Family(FamilyEdit::Wrap {
            plate: clip.id(),
            titles,
            frames,
            at,
        }));
    }
}
