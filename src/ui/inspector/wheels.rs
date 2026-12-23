//! Круги цветокоррекции в инспекторе. Соседние ручки-круги стоят вместе: по два в ряд, а где
//! места мало — один круг и выбор зоны над ним.
use super::{
    keys::keyframe_controls,
    knob_owner::KnobOwner,
    knobs::{KnobPanel, Row, plain_row},
    rows::{Edits, RIGHT_MARGIN},
};
use crate::{
    model::keyframe::KeyframeParameter,
    theme::fonts,
    widgets::{
        chrome::{IconButtonSpec, icon_button_with},
        control::Selection,
        icons::IconKind,
        number_field::{NumberEdit, NumberField, NumberSpec, NumberValue},
        segmented::segmented,
        tone_strip::tone_strip,
        wheel::{BRIGHTNESS_WIDTH, brightness_slider, color_disc},
    },
    workspace::scopes::ScopeKind,
};
use effect_catalog::{Id, Knob, KnobKind, KnobScope, KnobValue, TonesKnob, WheelKnob};
use egui::{Align, Align2, Layout, Rect, Sense, Ui, Vec2};

/// В более низком окне четыре круга заняли бы всю вкладку.
const TALL_ENOUGH: f32 = 560.0;
const DISC: std::ops::RangeInclusive<f32> = 72.0..=132.0;
/// Просвет между диском и ползунком яркости.
const DISC_GAP: f32 = 6.0;
const TITLE_HEIGHT: f32 = 22.0;
const FIELD: f32 = 52.0;
const RESET: f32 = 18.0;
/// Место ромбика ключа вместе со стрелками по бокам.
const KEY_ROOM: f32 = 22.0;
const KEY_SIZE: f32 = 16.0;

/// Круг, готовый к показу.
#[derive(Clone, Copy)]
struct Wheel<'a> {
    knob: &'a Knob,
    limits: &'a WheelKnob,
    value: [f32; 3],
}

pub(super) fn show(ui: &mut Ui, panel: &KnobPanel<'_>, knobs: &[&Knob], edits: &mut Edits) {
    let wheels: Vec<Wheel<'_>> = knobs.iter().filter_map(|knob| wheel(panel, knob)).collect();
    let Some(first) = wheels.first() else {
        return;
    };
    ui.add_space(4.0);
    let width = ui.available_width() - RIGHT_MARGIN / 2.0;
    let gap = ui.spacing().item_spacing.x;
    let narrowest = DISC.start() + DISC_GAP + BRIGHTNESS_WIDTH;
    let half = (width - gap) / 2.0;
    let is_roomy = ui.clip_rect().height() >= TALL_ENOUGH && half >= narrowest;
    if is_roomy && wheels.len() > 1 {
        for pair in wheels.chunks(2) {
            ui.horizontal_top(|line| {
                for wheel in pair {
                    cell(line, panel, *wheel, half, edits);
                }
            });
        }
        return;
    }
    // Выбор зоны помнится до закрытия программы и общий для всех правок.
    let kept = egui::Id::new(("chosen-wheel", first.knob.id().as_str()));
    let mut chosen = ui.data(|data| data.get_temp::<Id>(kept));
    if !wheels.iter().any(|wheel| Some(wheel.knob.id()) == chosen) {
        chosen = Some(first.knob.id());
    }
    if wheels.len() > 1 {
        let zones: Vec<_> = wheels
            .iter()
            .map(|wheel| (Some(wheel.knob.id()), wheel.knob.name()))
            .collect();
        ui.allocate_ui(Vec2::new(width, 0.0), |line| {
            segmented(line, &zones, &mut chosen, panel.config);
        });
        if let Some(id) = chosen {
            ui.data_mut(|data| data.insert_temp(kept, id));
        }
    }
    let shown = wheels
        .iter()
        .find(|wheel| Some(wheel.knob.id()) == chosen)
        .unwrap_or(first);
    cell(ui, panel, *shown, width, edits);
}

fn wheel<'a>(panel: &KnobPanel<'_>, knob: &'a Knob) -> Option<Wheel<'a>> {
    let KnobKind::Wheel(limits) = knob.kind() else {
        return None;
    };
    match panel.owner.value(knob.id()) {
        Some(KnobValue::Vector3(value)) => Some(Wheel {
            knob,
            limits,
            value,
        }),
        // Значение другого вида документ не принимает.
        _ => None,
    }
}

/// Один круг: название с ключом, диск с ползунком и число яркости.
fn cell(ui: &mut Ui, panel: &KnobPanel<'_>, wheel: Wheel<'_>, width: f32, edits: &mut Edits) {
    let Wheel { knob, value, .. } = wheel;
    let room = width - DISC_GAP - BRIGHTNESS_WIDTH;
    let diameter = room.clamp(*DISC.start(), *DISC.end());
    let changed = ui.push_id(knob.id().as_str(), |ui| {
        let layout = Layout::top_down(Align::Center);
        let cell = ui.allocate_ui_with_layout(Vec2::new(width, 0.0), layout, |ui| {
            ui.set_width(width);
            let reset = title(ui, panel, wheel, edits);
            let turned = controls(ui, panel, wheel, diameter, edits);
            reset.or(turned)
        });
        cell.inner
    });
    if let Some(next) = changed.inner.filter(|next| *next != value) {
        let set = panel.owner.set(knob.id(), KnobValue::Vector3(next));
        edits.commands.extend(set);
    }
}

/// Название посередине, слева сброс, справа ключ. Отдаёт круг в покое, если его сбросили.
fn title(
    ui: &mut Ui,
    panel: &KnobPanel<'_>,
    wheel: Wheel<'_>,
    edits: &mut Edits,
) -> Option<[f32; 3]> {
    let KnobPanel {
        config,
        owner,
        availability,
        ..
    } = *panel;
    let Wheel { knob, value, .. } = wheel;
    let size = Vec2::new(ui.available_width(), TITLE_HEIGHT);
    let (place, response) = ui.allocate_exact_size(size, Sense::hover());
    response.on_hover_text(knob.about());
    let color = config.theme.text_primary;
    let painter = ui.painter();
    let shown = fonts::paint_strong(
        painter,
        place.center(),
        Align2::CENTER_CENTER,
        knob.name(),
        12.0,
        color,
    );
    let mut reset = None;
    if value != WheelKnob::AT_REST {
        let left = Rect::from_center_size(
            shown.left_center() - Vec2::new(KEY_ROOM, 0.0),
            Vec2::splat(RESET),
        );
        let hint = format!("Reset {}", knob.name());
        let button = IconButtonSpec {
            size: RESET,
            kind: IconKind::Reset,
            color: config.theme.text_secondary,
            selection: Selection::Normal,
            tooltip: &hint,
        };
        // Отдельная область не занимает места в строке: иначе круг прыгал бы, когда кнопка появляется.
        let mut beside = ui.new_child(egui::UiBuilder::new().max_rect(left));
        if icon_button_with(&mut beside, button, availability, config).clicked() {
            reset = Some(WheelKnob::AT_REST);
        }
    }
    if let KnobOwner::Clip {
        selection,
        instance,
        ..
    } = owner
    {
        let right = shown.right_center() + Vec2::new(KEY_ROOM, 0.0);
        let slot = Rect::from_center_size(right, Vec2::splat(KEY_SIZE));
        let parameter = KeyframeParameter::Effect {
            effect: instance.id(),
            key: knob.id(),
        };
        keyframe_controls(ui, config, selection, parameter, slot, availability, edits);
    }
    reset
}

fn controls(
    ui: &mut Ui,
    panel: &KnobPanel<'_>,
    wheel: Wheel<'_>,
    diameter: f32,
    edits: &mut Edits,
) -> Option<[f32; 3]> {
    let KnobPanel {
        config,
        availability,
        ..
    } = *panel;
    let Wheel {
        knob,
        limits,
        value: [blue, red, stops],
    } = wheel;
    let name = knob.name();
    let limits = limits.brightness();
    let size = Vec2::new(diameter + DISC_GAP + BRIGHTNESS_WIDTH, diameter);
    let layout = Layout::left_to_right(Align::Center);
    let pair = ui.allocate_ui_with_layout(size, layout, |line| {
        line.spacing_mut().item_spacing.x = DISC_GAP;
        let tint = [blue, red];
        let disc = color_disc(line, name, tint, diameter, availability, config);
        let slider = brightness_slider(line, name, stops, limits, diameter, availability, config);
        (disc, slider)
    });
    let (disc, slider) = pair.inner;
    edits.drag.follow(&disc.response);
    edits.drag.follow(&slider.response);
    if disc.response.is_pointer_button_down_on() {
        edits.scope = Some(knob.scope().map_or(ScopeKind::Vectorscope, scope_kind));
    }
    let label = format!("{name} brightness in stops");
    let spec = NumberSpec::new("stops", &label)
        .range(f64::from(limits.least)..=f64::from(limits.most))
        .step(0.01)
        .decimals(2)
        .width(FIELD);
    let shown = NumberValue::Single(f64::from(stops));
    let field = NumberField::new(spec, shown, config).show(ui, availability);
    edits.drag.follow(&field.response);
    if slider.response.is_pointer_button_down_on() || field.response.is_pointer_button_down_on() {
        edits.scope = Some(ScopeKind::Waveform);
    }
    if let Some([blue, red]) = disc.changed {
        return Some([blue, red, stops]);
    }
    let typed = match field.edit {
        NumberEdit::Changed(typed) => Some(typed as f32),
        _ => None,
    };
    slider.changed.or(typed).map(|stops| [blue, red, stops])
}

/// Строка с границами зон.
pub(super) fn tones_row(
    ui: &mut Ui,
    panel: &KnobPanel<'_>,
    knob: &Knob,
    tones: &TonesKnob,
    borders: [f32; 2],
    edits: &mut Edits,
) -> Row {
    let (strip, key_slot) = plain_row(ui, panel, knob, |line| {
        let width = line.available_width() - RIGHT_MARGIN;
        let (availability, config) = (panel.availability, panel.config);
        let name = knob.name();
        tone_strip(line, name, borders, tones, width, availability, config)
    });
    edits.drag.follow(&strip.response);
    if strip.response.is_pointer_button_down_on() {
        edits.scope = Some(ScopeKind::Waveform);
    }
    Row {
        edited: strip.changed.map(KnobValue::Vector2),
        key_slot,
    }
}

/// Прибор, который автор эффекта назвал для ручки.
pub(super) const fn scope_kind(scope: KnobScope) -> ScopeKind {
    match scope {
        KnobScope::Waveform => ScopeKind::Waveform,
        KnobScope::Parade => ScopeKind::Parade,
        KnobScope::Vectorscope => ScopeKind::Vectorscope,
    }
}
