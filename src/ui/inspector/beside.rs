//! За кем клип стоит: сосед, сторона и просвет. Ряд и столбик собирают одной кнопкой из выделенных.
use super::{
    rows::{Edits, Home, NumberRowSpec, TypedRange, choice_row, combo_row, number_row},
    selection_view::{InspectorSelection, PropertyValue},
};
use crate::widgets::deed::{self, LeadsTo as _};
use crate::{
    config::AppConfig,
    editor::{EditorCommand, FamilyEdit},
    engine::titles::letters_shift,
    model::{
        beside::{Beside, GAP_LIMIT, Side},
        pivot::PivotSpot,
        project::{Clip, LineUp},
        text::TextEdit,
    },
    widgets::{chrome::SliderScale, control::Availability, menu::menu_marked_row},
};
use egui::{Button, Ui};

const ON_ITS_OWN: &str = "On its own";
/// Ход ползунка просвета; набрать можно и больше.
const USUAL_GAPS: std::ops::RangeInclusive<f32> = 0.0..=200.0;

/// Сосед одного клипа.
pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    clip: &Clip,
    neighbours: &[&Clip],
    availability: Availability,
    edits: &mut Edits,
) {
    let at = selection.playhead();
    let beside = clip.beside();
    let document = selection.document();
    let current = beside.and_then(|own| own.pieces.iter().find_map(|id| document.clip(*id)));
    let shown = current.map_or(ON_ITS_OWN, Clip::title);
    let mut wanted: Option<Option<Beside>> = None;
    deed::leading(ui, &["clip.stand_beside"], |ui| {
        combo_row(ui, config, "Next to", shown, availability, |menu| {
            if menu_marked_row(menu, ON_ITS_OWN, beside.is_none(), config).clicked() {
                wanted = Some(None);
            }
            for neighbour in neighbours {
                let is_current = beside.is_some_and(|own| own.pieces.contains(&neighbour.id()));
                if menu_marked_row(menu, neighbour.title(), is_current, config).clicked() {
                    wanted = document
                        .beside_now(clip.id(), neighbour.id(), at, selection.knowledge())
                        .map(Some);
                }
            }
            if wanted.is_some() {
                menu.close();
            }
        })
    });
    if let Some(own) = beside {
        let sides = Side::ALL.map(|side| (side, side.label()));
        let side = deed::leading(ui, &["clip.stand_beside"], |ui| {
            choice_row(ui, config, availability, "Side", &sides, Some(own.side))
        });
        if let Some(side) = side {
            wanted = Some(Some(Beside {
                side,
                ..own.clone()
            }));
        }
        let spec = NumberRowSpec {
            label: "Gap",
            id_salt: "beside-gap",
            range: USUAL_GAPS,
            typed: TypedRange::Wider(-GAP_LIMIT..=GAP_LIMIT),
            suffix: "px",
            decimals: 0,
            step: 1.0,
            scale: SliderScale::Linear,
            home: Home::Absent,
        };
        let gap = PropertyValue::Single(own.gap);
        let row = deed::leading(ui, &["clip.stand_beside"], |ui| {
            number_row(ui, config, spec, gap, availability, &mut edits.drag)
        });
        if let Some(gap) = row.value {
            wanted = Some(Some(Beside { gap, ..own.clone() }));
        }
    }
    if let Some(beside) = wanted {
        let clip = clip.id();
        let edit = FamilyEdit::StandBeside { clip, beside, at };
        edits.commands.push(EditorCommand::Family(edit));
    }
}

/// Кнопки ряда и столбика для нескольких клипов.
pub(super) fn show_lines(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    if !selection.clips().all(Clip::has_drawn_size) {
        return;
    }
    let ways = [(LineUp::Row, "Row"), (LineUp::Column, "Column")];
    ui.horizontal(|row| {
        row.colored_label(config.theme.text_secondary, "Line up");
        for (way, label) in ways {
            let button = row.add_enabled(availability.is_enabled(), Button::new(label));
            let hint =
                "Each one stands after the one before it. When one grows, the rest move over";
            let button = button.leads_to(&["clip.line_up", "title.hold_at", "clip.hold_in_place"]);
            if button.on_hover_text(hint).clicked() {
                edits.commands.push(line_up(selection, way));
            }
        }
    });
}

/// Собирает клипы в ряд. Титры в нём держатся за край, от которого ряд растёт: первый, став длиннее, не
/// уезжает назад.
fn line_up(selection: &InspectorSelection<'_>, way: LineUp) -> EditorCommand {
    let at = selection.playhead();
    let frame = selection.document().settings().frame_size();
    let held = selection.clips().filter_map(|clip| {
        let style = clip.text_presentation()?.style();
        // Край, который выбрал человек, остаётся.
        let spot = match (style.room.hold, way) {
            (Some(_), _) => return None,
            (None, LineUp::Row) => PivotSpot::LEFT,
            (None, LineUp::Column) => style.held_spot().at_top(),
        };
        let edit = TextEdit::Hold(Some(spot));
        let by = letters_shift(clip, at, frame, edit.clone());
        let clip = clip.id();
        Some([
            EditorCommand::EditClipText { clip, edit },
            EditorCommand::HoldClipInPlace { clip, by },
        ])
    });
    let mut commands: Vec<_> = held.flatten().collect();
    let clips = selection.clips().map(Clip::id).collect();
    commands.push(EditorCommand::Family(FamilyEdit::LineUp { clips, way, at }));
    EditorCommand::Group(commands)
}
