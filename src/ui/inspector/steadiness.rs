//! Стабилизация клипа: как ведёт себя камера и сколько картинки можно отдать за это.
use super::{
    TrackRequest,
    rows::{
        Edits, Home, NumberRowSpec, TypedRange, combo_row, label_column, number_row, section_header,
    },
    sections::SWITCH_INSET,
    selection_view::{InspectorSelection, PropertyValue},
    tracks::{TrackPanel, search_row},
};
use crate::widgets::deed::LeadsTo as _;
use crate::{
    config::AppConfig,
    model::{
        ids::ObjectId,
        project::{Clip, Follower, TrackFor},
        steadiness::{EdgeCover, Steadiness, SteadyMode},
    },
    state::{
        prepared::PreparedView,
        steadiness::{Holding, SteadyView},
    },
    widgets::{
        chrome::{SliderScale, toggle_switch_with},
        control::{Availability, Selection},
        menu::{menu_marked_row, menu_row, menu_separator},
        segmented::segmented,
    },
};
use egui::{Button, Ui};

const GAP: f32 = 4.0;
const HINT: &str = "Smooth: the camera glides. Tripod: it stands still. \
     Object: a tracked object stays in place";

/// Что выбрано у клипов.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Choice {
    Off,
    Smooth,
    Tripod,
    Object,
    /// У выбранных клипов по-разному.
    Mixed,
}

impl Choice {
    fn of(clip: &Clip) -> Self {
        clip.steadiness()
            .map_or(Self::Off, |steadiness| match steadiness.mode() {
                SteadyMode::Smooth => Self::Smooth,
                SteadyMode::Tripod => Self::Tripod,
                SteadyMode::Object(_) => Self::Object,
            })
    }
}

/// Что известно о выделенном клипе.
pub(super) struct StabilizeView<'a> {
    pub(super) answer: &'a SteadyView,
    pub(super) edges: PreparedView,
}

/// Раздел «Stabilize» снятых клипов.
pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    panel: TrackPanel<'_>,
    view: &StabilizeView<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    let is_filmed = |clip: &Clip| panel.document.can_be_steadied(clip);
    if selection.is_empty() || !selection.clips().all(is_filmed) {
        return;
    }
    section_header(ui, config, "Stabilize", None, availability);
    let mut choices = selection.clips().map(Choice::of);
    let first = choices.next().unwrap_or(Choice::Off);
    let current = if choices.all(|choice| choice == first) {
        first
    } else {
        Choice::Mixed
    };
    let wanted = choose(ui, config, current, availability);
    if wanted != current {
        switch_to(wanted, selection, panel, edits);
    }
    if let Some(clip) = selection.single_clip() {
        if current == Choice::Object {
            object_row(ui, config, panel, clip, availability, edits);
        }
        let subject = TrackFor::Follower(Follower::Frame(clip.id()));
        let searches = panel.tool.searches.iter();
        for search in searches.filter(|search| search.subject == subject) {
            search_row(ui, config, search, edits);
        }
    }
    if matches!(current, Choice::Off | Choice::Mixed) {
        return;
    }
    knobs(ui, config, selection, current, availability, edits);
    edges_row(ui, config, selection, availability, edits);
    show_state(
        ui,
        config,
        selection,
        view.answer,
        current,
        availability,
        edits,
    );
    show_edges(ui, config, view.edges);
}

fn choose(ui: &mut Ui, config: &AppConfig, current: Choice, availability: Availability) -> Choice {
    let mut wanted = current;
    let row = ui.scope(|ui| {
        if !availability.is_enabled() {
            ui.disable();
        }
        let choices = [
            (Choice::Off, "Off"),
            (Choice::Smooth, "Smooth"),
            (Choice::Tripod, "Tripod"),
            (Choice::Object, "Object"),
        ];
        segmented(ui, &choices, &mut wanted, config);
    });
    row.response.on_hover_text(HINT);
    ui.add_space(GAP);
    wanted
}

/// Просьба клипа, а если её не было — обычная.
fn known(clip: &Clip) -> Steadiness {
    clip.steadiness().copied().unwrap_or_default()
}

fn switch_to(
    wanted: Choice,
    selection: &InspectorSelection<'_>,
    panel: TrackPanel<'_>,
    edits: &mut Edits,
) {
    let mode = match wanted {
        Choice::Mixed => return,
        Choice::Off => {
            edits.commands.extend(selection.change_steadiness(|_| None));
            return;
        }
        Choice::Smooth => SteadyMode::Smooth,
        Choice::Tripod => SteadyMode::Tripod,
        Choice::Object => {
            hold_object(selection, panel, edits);
            return;
        }
    };
    let change = |clip: &Clip| Some(known(clip).with_mode(mode));
    edits.commands.extend(selection.change_steadiness(change));
}

/// Держит первый отслеженный предмет, а если таких нет — просит его обвести.
fn hold_object(selection: &InspectorSelection<'_>, panel: TrackPanel<'_>, edits: &mut Edits) {
    let Some(clip) = selection.single_clip() else {
        return;
    };
    let objects = panel.document.tracked_objects();
    let source = clip.media_source();
    let first = source.and_then(|source| objects.of(source).next());
    match first {
        Some(object) => hold(selection, object.id(), edits),
        None => edits.track = Some(draw(clip)),
    }
}

fn hold(selection: &InspectorSelection<'_>, object: ObjectId, edits: &mut Edits) {
    let change = |clip: &Clip| Some(known(clip).with_mode(SteadyMode::Object(object)));
    edits.commands.extend(selection.change_steadiness(change));
}

fn draw(clip: &Clip) -> TrackRequest {
    TrackRequest::Draw(TrackFor::Follower(Follower::Frame(clip.id())))
}

/// За какой предмет держится кадр.
fn object_row(
    ui: &mut Ui,
    config: &AppConfig,
    panel: TrackPanel<'_>,
    clip: &Clip,
    availability: Availability,
    edits: &mut Edits,
) {
    let objects = panel.document.tracked_objects();
    let current = clip.steadiness().and_then(|it| match it.mode() {
        SteadyMode::Object(object) => objects.get(object),
        SteadyMode::Smooth | SteadyMode::Tripod => None,
    });
    let Some((current, source)) = current.zip(clip.media_source()) else {
        return;
    };
    let shown = current.name();
    combo_row(ui, config, "Hold", shown, availability, |menu| {
        for object in objects.of(source) {
            let is_current = object.id() == current.id();
            let row = menu_marked_row(menu, object.name(), is_current, config);
            if row.clicked() && !is_current {
                let mode = SteadyMode::Object(object.id());
                let command = super::selection_view::steadiness_command(
                    clip,
                    Some(known(clip).with_mode(mode)),
                );
                edits.commands.extend(command);
            }
        }
        menu_separator(menu, config);
        if menu_row(menu, "Track an object…", config).clicked() {
            edits.track = Some(draw(clip));
        }
    });
}

fn knobs(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    current: Choice,
    availability: Availability,
    edits: &mut Edits,
) {
    let percent = |label, id_salt, range, home| NumberRowSpec {
        label,
        id_salt,
        range,
        typed: TypedRange::AsSlider,
        suffix: "%",
        decimals: 0,
        step: 1.0,
        scale: SliderScale::Linear,
        home: Home::At(home),
    };
    // Штативу и предмету сила ни к чему: они либо стоят, либо нет.
    if current == Choice::Smooth {
        let spec = percent(
            "Strength",
            "steady-strength",
            Steadiness::STRENGTHS,
            Steadiness::USUAL_STRENGTH,
        );
        let value = selection.clip_value(|clip| known(clip).strength());
        let row = number_row(ui, config, spec, value, availability, &mut edits.drag);
        if let Some(strength) = row.value {
            let change = |clip: &Clip| Some(known(clip).with_strength(strength));
            edits.commands.extend(selection.change_steadiness(change));
        }
    }
    let spec = percent(
        "Max zoom",
        "steady-zoom",
        Steadiness::ZOOMS,
        Steadiness::USUAL_ZOOM,
    );
    let value = selection.clip_value(|clip| known(clip).most_zoom());
    let row = number_row(ui, config, spec, value, availability, &mut edits.drag);
    if let Some(zoom) = row.value {
        let change = |clip: &Clip| Some(known(clip).with_most_zoom(zoom));
        edits.commands.extend(selection.change_steadiness(change));
    }
}

/// Закрывать ли края тем, что камера сняла там раньше или позже.
fn edges_row(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    const LABEL: &str = "Fill edges";
    let filled = selection.clip_value(|clip| known(clip).edges() == EdgeCover::Neighbors);
    let row = ui.horizontal(|row| {
        label_column(row, LABEL, config);
        row.add_space(SWITCH_INSET);
        let is_on = filled == PropertyValue::Single(true);
        if toggle_switch_with(row, Selection::of(is_on), LABEL, availability, config).clicked() {
            let edges = if is_on {
                EdgeCover::Zoom
            } else {
                EdgeCover::Neighbors
            };
            let change = |clip: &Clip| Some(known(clip).with_edges(edges));
            edits.commands.extend(selection.change_steadiness(change));
        }
    });
    row.response
        .on_hover_text("Shows at the edges what the camera saw there a moment before or after");
}

/// Как идёт достройка краёв: пока она не кончилась, картинка приближена сильнее.
fn show_edges(ui: &mut Ui, config: &AppConfig, edges: PreparedView) {
    let text = match edges {
        PreparedView::Settled => return,
        PreparedView::Working(share) => {
            format!("Filling the edges… {:.0}%", (share * 100.0).floor())
        }
        PreparedView::OnExport => {
            "Background rendering is off, so the edges are filled on export.".to_owned()
        }
        PreparedView::Failed | PreparedView::PartlyFailed => {
            "The edges cannot be filled, so the picture is zoomed in.".to_owned()
        }
    };
    ui.colored_label(config.theme.text_secondary, text);
}

/// Чем кончилась работа, и кнопка, если делу поможет приближение побольше.
fn show_state(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    view: &SteadyView,
    current: Choice,
    availability: Availability,
    edits: &mut Edits,
) {
    let note = |ui: &mut Ui, text: String| {
        ui.colored_label(config.theme.text_secondary, text);
    };
    let holding = match view {
        SteadyView::Absent => return,
        SteadyView::Working(share) => {
            let percent = (share * 100.0).floor();
            return note(ui, format!("Studying the camera… {percent:.0}%"));
        }
        SteadyView::Failed(reason) => return note(ui, reason.clone()),
        SteadyView::Ready {
            zoom,
            holding,
            unseen,
        } => {
            if *unseen >= 1.0 {
                note(
                    ui,
                    format!(
                        "Nothing to hold on to in {unseen:.0}% of the clip, so the camera is guessed there."
                    ),
                );
            }
            if *holding == Holding::Held {
                let percent = (zoom - 1.0) * 100.0;
                return note(ui, format!("Zoomed in {percent:.0}% to hide the edges"));
            }
            *holding
        }
    };
    let trouble = match current {
        Choice::Object => "The object moves too far to hold it, so the frame follows it.",
        _ => "The camera moves too far to stand still, so it glides.",
    };
    let Holding::Needs(percent) = holding else {
        return note(ui, format!("{trouble} Trim the clip or choose Smooth."));
    };
    note(ui, trouble.to_owned());
    let button = Button::new(format!("Zoom in {percent:.0}% to hold"));
    if ui
        .add_enabled(availability.is_enabled(), button)
        .leads_to(&["stabilize.study"])
        .clicked()
    {
        let change = |clip: &Clip| Some(known(clip).with_most_zoom(percent));
        edits.commands.extend(selection.change_steadiness(change));
    }
}
