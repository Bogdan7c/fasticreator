//! Графика снаружи: её цвета и файл, из которого она пришла.
//!
//! Одинаковые цвета собраны в один, поэтому логотип перекрашивается одной ручкой. Перекраска лежит на
//! самом клипе: копии того же логотипа остаются прежними.
use super::{
    knob_owner::KnobOwner,
    knobs::{self, KnobPanel},
    rows::{Edits, label_column, section_header},
    sections::SWITCH_INSET,
    selection_view::InspectorSelection,
};
use crate::widgets::deed;
use crate::{
    config::AppConfig,
    editor::{CompoundEdit, EditorCommand},
    model::{
        project::{Clip, Project, Swatch},
        time::Time,
    },
    ui::editor_request::EditorActionRequest,
    widgets::{
        chrome::toggle_switch_with,
        control::{Availability, Selection},
    },
};
use egui::{Button, Ui};
use property::Knob;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

/// Столько цветов видно сразу. У картинки с сотней оттенков остальные лежат под «More».
const SHOWN_COLORS: usize = 6;
/// Раздел ручек, который открывают щелчком.
const REST: &str = "More";

/// Как зовут цвета по порядку: сначала тот, которым покрашено больше всего.
fn name_of(index: usize) -> String {
    match index {
        0 => "Main".to_owned(),
        1 => "Accent".to_owned(),
        _ => format!("Color {}", index + 1),
    }
}

/// Сколько деталей перекрасит ручка: видно в подсказке.
fn about(swatch: &Swatch) -> String {
    let parts = if swatch.parts == 1 { "part" } else { "parts" };
    format!("{}, {} {parts}", swatch.shade.label(), swatch.parts)
}

/// Ручки цветов графики `clip`. `None` — это не графика или красить в ней нечего.
///
/// `at` — момент на экране: вид бывает по ключам, и цвета у каждого свои.
fn swatches(document: &Project, clip: &Clip, at: Time) -> Option<Vec<Knob>> {
    let compound = clip.compound()?;
    if !document.is_graphic(compound) {
        return None;
    }
    let chart = document
        .compound(compound)
        .filter(|entry| entry.chart().is_some());
    let palette = document.palette(compound, clip.look_at(at));
    let knobs = palette.iter().enumerate().filter_map(|(index, swatch)| {
        let name = chart.and_then(|chart| document.chart_ink_name(chart, swatch.shade));
        let name = name.unwrap_or_else(|| name_of(index));
        let knob = swatch.shade.knob(&name, &about(swatch))?;
        Some(if index < SHOWN_COLORS {
            knob
        } else {
            knob.in_group(REST)
        })
    });
    let knobs: Vec<_> = knobs.collect();
    (!knobs.is_empty()).then_some(knobs)
}

pub(super) fn colors(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    document: &Project,
    availability: Availability,
    edits: &mut Edits,
) {
    let Some(clip) = selection.single_clip() else {
        return;
    };
    let Some(knobs) = swatches(document, clip, selection.playhead()) else {
        return;
    };
    let is_painted = clip.repaint().is_some_and(|repaint| !repaint.is_empty());
    let reset = is_painted.then_some("Return the colors the graphic was made with");
    if deed::leading(ui, &["graphic.reset_paint"], |ui| {
        section_header(ui, config, "Colors", reset, availability)
    }) {
        let reset = EditorCommand::ResetPaint { clip: clip.id() };
        edits.commands.push(reset);
    }
    let panel = KnobPanel {
        config,
        owner: KnobOwner::Paint {
            selection,
            clip,
            knobs: &knobs,
        },
        availability,
        frame_aspect: document.settings().frame_size().aspect_ratio(),
    };
    knobs::show(ui, &panel, edits);
}

/// Файл графики: обновлять ли её вслед за ним и что с ним не так.
pub(super) fn file(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    document: &Project,
    problems: &HashMap<PathBuf, String>,
    availability: Availability,
    edits: &mut Edits,
) {
    let compound = selection.single_clip().and_then(Clip::compound);
    let Some(known) = compound.and_then(|id| document.compound(id)) else {
        return;
    };
    let Some(file) = known.file() else {
        return;
    };
    section_header(ui, config, "File", None, availability);
    const FOLLOW: &str = "Update when the file changes";
    ui.horizontal(|row| {
        row.label(FOLLOW);
        row.add_space(SWITCH_INSET);
        let state = Selection::of(file.is_followed);
        if deed::leading(row, &["graphic.set_followed"], |row| {
            toggle_switch_with(row, state, FOLLOW, availability, config)
        })
        .clicked()
        {
            let follow = CompoundEdit::FollowFile {
                compound: known.id(),
                is_followed: !file.is_followed,
            };
            edits.commands.push(EditorCommand::Compound(follow));
        }
    })
    .response
    .on_hover_text("What you changed yourself stays: the file only changes what you did not touch");
    let path = Path::new(&file.path);
    ui.horizontal(|row| {
        let name = path.file_name().unwrap_or(path.as_os_str());
        label_column(row, "Drawing", config);
        let choose = Button::new(name.to_string_lossy()).truncate();
        let choose = row.add_enabled(availability.is_enabled(), choose);
        let choose = choose.on_hover_text(format!("{}\nClick to choose another file", file.path));
        if choose.clicked() {
            edits.request = Some(EditorActionRequest::RelinkDrawing);
        }
    });
    if let Some(problem) = problems.get(path) {
        let text = format!("The file cannot be read: {problem}. The graphic stays as it was.");
        ui.colored_label(config.theme.conflict, text);
    }
}
