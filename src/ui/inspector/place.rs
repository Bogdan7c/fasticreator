//! Место клипа и точка, вокруг которой он растёт и вертится.
//!
//! Место — одна строка с двумя числами: ключ у неё один, поэтому между ключами получается путь.
//! Развести её на две строки можно правой кнопкой. Точка вращения выбирается одним щелчком из
//! девяти готовых мест, а на картинке её двигает тот, кому этого мало.
use super::columns::label_width;
use super::knobs::NARROWEST_FIELD;
use super::{
    PivotRequest,
    keys::keyframe_controls,
    lead,
    outside::offer_row,
    rows::{Edits, RIGHT_MARGIN, ROW_HEIGHT, combo_row, key_slot, label_column, reset_beside},
    sections::{clip_spec, show_clip_number},
    selection_view::{InspectorSelection, PropertyValue},
};
use crate::widgets::deed::LeadsTo as _;
use crate::{
    config::AppConfig,
    editor::{EditorAction, EditorCommand},
    engine::resting_area,
    model::{
        keyframe::{KeyframeParameter, StyleParameter},
        knobs,
        mask::MaskVector,
        pivot::PivotSpot,
        project::{Clip, PlaceAxes},
        settings::FrameSize,
    },
    widgets::{
        chrome::report_button_accessibility,
        control::Availability,
        menu::{MENU_WIDTH, menu_marked_row, menu_row, menu_separator},
        number_field::{NumberEdit, NumberField, NumberSpec, NumberValue},
    },
};
use egui::{Popup, Pos2, Rect, Sense, Ui, Vec2};
use property::KnobKind;

/// Точка вращения не там, где одно из готовых мест.
const CUSTOM: &str = "Custom";
/// Ближе этого точка стоит на готовом месте, в пикселях проекта.
const ON_SPOT: f32 = 0.5;
const SPOT_CELL: f32 = 30.0;
const SPOT_DOT: f32 = 3.5;

/// Место одной строкой: X и Y рядом, ключ общий.
pub(super) fn position_row(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    let position = &*knobs::POSITION;
    let KnobKind::Vector(vector) = position.kind() else {
        return;
    };
    let free = lead::availability(selection, KeyframeParameter::Position, availability);
    let limits = vector.limits();
    let shown = [
        selection.style_value(|style| style.pos_x),
        selection.style_value(|style| style.pos_y),
    ];
    let is_home = selection.clips().all(|clip| {
        let (style, home) = (selection.style_of(clip), selection.home_of(clip));
        (style.pos_x, style.pos_y) == (home.x, home.y)
    });
    let left = ui.max_rect().left();
    let line = ui.horizontal(|line| {
        line.set_width(line.available_width());
        let right = line.max_rect().right();
        label_column(line, position.name(), config);
        let gap = line.spacing().item_spacing.x;
        let width = (line.available_width() - RIGHT_MARGIN - gap) / 2.0;
        let mut entered = [None; 2];
        for ((part, axis), entered) in shown.into_iter().zip(["X", "Y"]).zip(&mut entered) {
            let label = format!("{} {axis}", position.name());
            let spec = NumberSpec::new(axis, &label)
                .suffix("px")
                .range(f64::from(limits.least)..=f64::from(limits.most))
                .step(1.0)
                .decimals(0)
                .width(width.max(NARROWEST_FIELD));
            let value = match part {
                PropertyValue::Single(part) => NumberValue::Single(f64::from(part)),
                PropertyValue::Mixed => NumberValue::Mixed,
            };
            let field = NumberField::new(spec, value, config).show(line, free);
            edits.drag.follow(&field.response);
            if let NumberEdit::Changed(number) = field.edit {
                *entered = Some(number as f32);
            }
        }
        (entered, right)
    });
    let ([x, y], right) = line.inner;
    if x.is_some() || y.is_some() {
        edits.commands.extend(selection.change_style(|style| {
            style.pos_x = x.unwrap_or(style.pos_x);
            style.pos_y = y.unwrap_or(style.pos_y);
        }));
    }
    let slot = key_slot(right, line.response.rect.center().y);
    if !is_home && reset_beside(ui, config, slot, position.name(), free) {
        edits.commands.extend(selection.send_home());
    }
    let parameter = KeyframeParameter::Position;
    keyframe_controls(ui, config, selection, parameter, slot, availability, edits);
    let name_width = label_width(ui, line.response.rect.width(), config);
    let label = Rect::from_center_size(
        Pos2::new(left + name_width / 2.0, slot.center().y),
        Vec2::new(name_width, ROW_HEIGHT),
    );
    let named = (label, parameter);
    axes_menu(ui, config, named, PlaceAxes::Apart, selection, edits);
}

/// Место двумя строками: у каждой оси свои ключи и свой ползунок.
pub(super) fn axis_rows(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    frame: FrameSize,
    availability: Availability,
    edits: &mut Edits,
) {
    // Ползунок доходит до краёв настоящего кадра, каким бы он ни был.
    let halves = [
        (StyleParameter::PositionX, frame.width() as f32 / 2.0),
        (StyleParameter::PositionY, frame.height() as f32 / 2.0),
    ];
    for (parameter, half) in halves {
        let mut spec = clip_spec(parameter);
        spec.range = -half..=half;
        let top = ui.cursor().min;
        let name_width = label_width(ui, ui.available_width(), config);
        show_clip_number(ui, config, selection, parameter, spec, availability, edits);
        let label = Rect::from_min_size(top, Vec2::new(name_width, ROW_HEIGHT));
        let named = (label, parameter.into());
        axes_menu(ui, config, named, PlaceAxes::Together, selection, edits);
    }
}

/// Меню на названии строки: развести место на оси или собрать обратно.
fn axes_menu(
    ui: &Ui,
    config: &AppConfig,
    (label, parameter): (Rect, KeyframeParameter),
    wanted: PlaceAxes,
    selection: &InspectorSelection<'_>,
    edits: &mut Edits,
) {
    let id = ui.make_persistent_id(("place-axes", label.top() as i32));
    let response = ui.interact(label, id, Sense::click());
    let (action, hint) = match wanted {
        PlaceAxes::Apart => ("Separate X and Y", knobs::POSITION.about()),
        PlaceAxes::Together => ("Join X and Y", "X and Y have their own keyframes"),
    };
    Popup::context_menu(&response).show(|menu| {
        menu.set_min_width(MENU_WIDTH);
        if menu_row(menu, action, config)
            .leads_to(&["clip.set_place_axes"])
            .clicked()
        {
            let commands = selection
                .clips()
                .map(|clip| EditorCommand::SetClipPlaceAxes {
                    clip: clip.id(),
                    axes: wanted,
                });
            let group = EditorCommand::Group(commands.collect());
            edits.ready.push(EditorAction::Command(group));
            menu.close();
        }
        lead::offer_formula(menu, config, selection, parameter, &mut edits.ready);
        offer_row(menu, config, selection, parameter, &mut edits.ready);
    });
    response.on_hover_text(format!("{hint}\nRight click: {}", action.to_lowercase()));
}

/// Точка вращения: девять готовых мест на том, что у клипа видно.
pub(super) fn pivot_row(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    let spots: Vec<_> = selection
        .clips()
        .map(|clip| (clip, current_spot(selection, clip)))
        .collect();
    let Some((_, first)) = spots.first().copied() else {
        return;
    };
    let is_common = spots.iter().all(|(_, spot)| *spot == first);
    let current = if is_common { first } else { None };
    let label = match current {
        Some(spot) => spot.label(),
        None if is_common => CUSTOM,
        None => "Mixed",
    };
    let mut chosen = None;
    let mut toggled = false;
    let shown_on_picture = selection.pivot_on_picture();
    let row = combo_row(ui, config, "Pivot", label, availability, |menu| {
        menu.set_min_width(MENU_WIDTH);
        chosen = spot_grid(menu, config, "Pivot", current);
        if selection.single_clip().is_some() {
            menu_separator(menu, config);
            let marked = shown_on_picture;
            toggled = menu_marked_row(menu, "Move it on the picture", marked, config).clicked();
        }
        if chosen.is_some() || toggled {
            menu.close();
        }
    });
    if let Some(spot) = chosen {
        let playhead = selection.playhead();
        let commands = selection.clips().filter_map(|clip| {
            let area = resting_area(selection.document(), clip, playhead, selection.knowledge())?;
            Some(EditorCommand::SetClipPivot {
                clip: clip.id(),
                pivot: spot.within(&area),
                seen_at: playhead,
            })
        });
        edits
            .commands
            .push(EditorCommand::Group(commands.collect()));
    }
    if toggled {
        edits.pivot = match selection.single_clip() {
            Some(clip) if !shown_on_picture => Some(PivotRequest::Show(clip.id())),
            _ => Some(PivotRequest::Hide),
        };
    }
    let width = label_width(ui, ui.available_width(), config);
    let place = Rect::from_min_size(row.min, Vec2::new(width, row.height()));
    ui.interact(place, ui.make_persistent_id("pivot-about"), Sense::hover())
        .on_hover_text("The point the clip grows and turns around. Moving it never moves the clip");
}

/// Готовое место, на котором точка стоит сейчас.
fn current_spot(selection: &InspectorSelection<'_>, clip: &Clip) -> Option<PivotSpot> {
    let pivot = clip.style().pivot;
    let area = resting_area(
        selection.document(),
        clip,
        selection.playhead(),
        selection.knowledge(),
    );
    let Some(area) = area else {
        // Пустому титру мерить нечего, но середина остаётся серединой.
        return PivotSpot::ALL
            .into_iter()
            .find(|spot| pivot == MaskVector::ZERO && spot.label() == "Center");
    };
    let is_on = |spot: &PivotSpot| spot.within(&area).minus(pivot).length() < ON_SPOT;
    PivotSpot::ALL.into_iter().find(is_on)
}

/// Девять точек клипа. `purpose` — для чего выбирают: этим словом их называет доступность.
pub(super) fn spot_grid(
    ui: &mut Ui,
    config: &AppConfig,
    purpose: &str,
    current: Option<PivotSpot>,
) -> Option<PivotSpot> {
    let theme = &config.theme;
    let size = Vec2::splat(SPOT_CELL * 3.0);
    let (area, _) = ui.allocate_exact_size(size, Sense::hover());
    let mut chosen = None;
    // Рамка вокруг точек — сам клип: место выбирают, глядя на неё, а не читая список.
    let frame = area.shrink(SPOT_CELL / 2.0);
    let line = egui::Stroke::new(1.0, theme.border_control);
    ui.painter()
        .rect_stroke(frame, 0.0, line, egui::StrokeKind::Middle);
    for (index, spot) in PivotSpot::ALL.into_iter().enumerate() {
        let corner = Vec2::new((index % 3) as f32, (index / 3) as f32) * SPOT_CELL;
        let cell = Rect::from_min_size(area.min + corner, Vec2::splat(SPOT_CELL));
        let id = ui.make_persistent_id(("pivot-spot", index));
        let response = ui.interact(cell, id, Sense::click());
        let name = format!("{purpose}: {}", spot.label());
        report_button_accessibility(&response, Availability::enabled(), &name);
        let is_current = current == Some(spot);
        let color = match (is_current, response.hovered()) {
            (true, _) => theme.accent,
            (false, true) => theme.text_primary,
            (false, false) => theme.text_secondary,
        };
        let radius = if is_current { SPOT_DOT + 1.5 } else { SPOT_DOT };
        ui.painter().circle_filled(cell.center(), radius, color);
        if response.on_hover_text(spot.label()).clicked() {
            chosen = Some(spot);
        }
    }
    chosen
}
