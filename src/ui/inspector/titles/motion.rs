//! Анимация титра: появление, уход и движение между ними.
//!
//! Готовое движение — это набор тех же ручек, что открываются под «Details»: любое можно
//! подправить. Выбранное сразу проигрывается в просмотре: на стоящем кадре его не видно.
use super::{
    super::rows::{
        HeaderButton, Home, NumberRowSpec, TypedRange, combo_row, label_column, number_row,
        section_header_with,
    },
    rows::TitleRows,
};
use crate::{
    config::AppConfig,
    model::{
        keyframe::EasingPreset,
        text::{
            CycleKind, MoveOrder, MovePreset, TextCycle, TextMotion, TextMove, TextPose, TextUnit,
        },
        time::{TICKS_PER_SECOND, Time, TimeRange},
    },
    theme::shape::CONTROL_RADIUS,
    widgets::{
        chrome::SliderScale,
        control::{Availability, ControlState, ControlStyle, Selection},
        curve_editor::curve_editor,
        icons::IconKind,
        menu::menu_marked_row,
        segmented::segmented,
    },
};
use egui::{Align2, FontId, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, WidgetType};

const COLUMNS: usize = 3;
const GAP: f32 = 6.0;
const CHIP_HEIGHT: f32 = 24.0;
/// Сколько показать после появления и до ухода: движение видно вместе с покоем.
const MARGIN: Time = Time::from_ticks(TICKS_PER_SECOND / 2);
/// Дольше повторяющееся движение не проигрывается: оно всё равно одинаковое.
const LONGEST_SAMPLE: Time = Time::from_ticks(TICKS_PER_SECOND * 3);

/// Место анимации на клипе.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slot {
    In,
    Out,
    Loop,
}

impl Slot {
    const ALL: [Self; 3] = [Self::In, Self::Out, Self::Loop];

    const fn label(self) -> &'static str {
        match self {
            Self::In => "In",
            Self::Out => "Out",
            Self::Loop => "Loop",
        }
    }

    fn is_used(self, motion: &TextMotion) -> bool {
        match self {
            Self::In => motion.entrance.is_some(),
            Self::Out => motion.exit.is_some(),
            Self::Loop => motion.cycle.is_some(),
        }
    }

    /// Отрезок клипа, на котором эту анимацию видно.
    fn sample(self, motion: &TextMotion, clip: TimeRange) -> TimeRange {
        let length =
            |part: Option<TextMove>| part.map_or(MARGIN, |part| plus(MARGIN, part.duration));
        let (start, end) = (clip.start(), clip.end());
        let after = |length: Time| plus(start, length);
        let (from, to) = match self {
            Self::In => (start, after(length(motion.entrance))),
            Self::Out => {
                let from = end.ticks().saturating_sub(length(motion.exit).ticks());
                (Time::from_ticks(from), end)
            }
            Self::Loop => (start, after(LONGEST_SAMPLE)),
        };
        TimeRange::assume(from.max(start), to.min(end))
    }
}

/// Длительность из файла бывает любой, поэтому сложение упирается в край шкалы.
fn plus(time: Time, by: Time) -> Time {
    Time::from_ticks(time.ticks().saturating_add(by.ticks()))
}

pub(super) fn show(ui: &mut Ui, rows: &mut TitleRows<'_, '_>) {
    let shown = rows.selection.title_motion();
    let motion = shown.single().copied();
    let id = egui::Id::new("title-motion-slot");
    let mut slot = ui.data(|kept| kept.get_temp(id)).unwrap_or(Slot::In);
    let can_play = motion.is_some_and(|motion| slot.is_used(&motion));
    let button = rows
        .selection
        .single_clip()
        .filter(|_| can_play)
        .map(|_| HeaderButton {
            icon: IconKind::Play,
            label: "Play this animation",
        });
    let play = section_header_with(ui, rows.config, "Animation", button, rows.availability);
    if play.is_some_and(|button| button.clicked()) {
        play_slot(rows, slot, motion.unwrap_or_default());
    }
    // Точка у подписи говорит, что анимация там есть: открывать вкладку для этого не нужно.
    let labels = Slot::ALL.map(|slot| {
        let used = motion.is_some_and(|motion| slot.is_used(&motion));
        let mark = if used { " •" } else { "" };
        (slot, format!("{}{mark}", slot.label()))
    });
    let choices: Vec<(Slot, &str)> = labels
        .iter()
        .map(|(slot, label)| (*slot, label.as_str()))
        .collect();
    segmented(ui, &choices, &mut slot, rows.config);
    ui.data_mut(|kept| kept.insert_temp(id, slot));
    ui.add_space(4.0);
    ui.push_id(slot.label(), |ui| match slot {
        Slot::In | Slot::Out => {
            // Разная анимация у титров: плитки не отмечены, но выбор достанется всем.
            let part = motion.and_then(|motion| match slot {
                Slot::Out => motion.exit,
                _ => motion.entrance,
            });
            show_move(ui, rows, slot, motion.is_some(), part);
        }
        Slot::Loop => show_cycle(ui, rows, motion.is_some(), motion.and_then(|now| now.cycle)),
    });
}

fn play_slot(rows: &mut TitleRows<'_, '_>, slot: Slot, motion: TextMotion) {
    let clip = rows.selection.single_clip();
    rows.edits.play = clip.map(|clip| slot.sample(&motion, clip.timeline()));
}

/// Ставит анимацию всем титрам и показывает её.
fn choose(rows: &mut TitleRows<'_, '_>, slot: Slot, change: impl Fn(&mut TextMotion)) {
    let mut now = rows.selection.title_motion().single().copied();
    rows.change_motion(&change);
    if let Some(motion) = &mut now {
        change(motion);
        if slot.is_used(motion) {
            play_slot(rows, slot, *motion);
        }
    }
}

fn set_move(motion: &mut TextMotion, slot: Slot, part: Option<TextMove>) {
    match slot {
        Slot::Out => motion.exit = part,
        Slot::In | Slot::Loop => motion.entrance = part,
    }
}

fn show_move(
    ui: &mut Ui,
    rows: &mut TitleRows<'_, '_>,
    slot: Slot,
    known: bool,
    part: Option<TextMove>,
) {
    let preset = part.as_ref().and_then(MovePreset::of);
    let none = ("None", None, known && part.is_none());
    let ready = MovePreset::ALL.map(|one| (one.label(), Some(one), preset == Some(one)));
    if let Some(chosen) = chips(ui, rows, std::iter::once(none).chain(ready)) {
        choose(rows, slot, |motion| {
            set_move(motion, slot, chosen.map(MovePreset::movement));
        });
    }
    let Some(part) = part else {
        return;
    };
    ui.add_space(2.0);
    // Правка одной ручки не трогает остальные даже у титров с разной анимацией.
    let change = |rows: &mut TitleRows<'_, '_>, change: &dyn Fn(&mut TextMove)| {
        rows.change_motion(&|motion: &mut TextMotion| {
            let place = match slot {
                Slot::Out => &mut motion.exit,
                Slot::In | Slot::Loop => &mut motion.entrance,
            };
            if let Some(place) = place {
                change(place);
            }
        });
    };
    // Остальные числа и есть вид анимации: тронешь одно, и она уже своя. К готовой возвращает её
    // кнопка сверху.
    let usual = preset.map(MovePreset::movement);
    if let Some(duration) = seconds_row(
        ui,
        rows,
        "Duration",
        part.duration,
        0.1..=5.0,
        usual.map(|it| it.duration),
    ) {
        change(rows, &|part| part.duration = duration);
    }
    if let Some(unit) = unit_row(ui, rows, part.unit) {
        change(rows, &|part| part.unit = unit);
    }
    if part.unit != TextUnit::Whole {
        if let Some(order) = combo(ui, rows, "Order", &orders(), part.order) {
            change(rows, &|part| part.order = order);
        }
        let hint = "Overlap";
        if let Some(overlap) =
            plain_row(ui, rows, hint, 0.0..=100.0, "%", part.overlap, Home::Absent)
        {
            change(rows, &|part| part.overlap = overlap);
        }
    }
    if !details_open(ui, rows.config) {
        return;
    }
    let knobs: [(
        &'static str,
        std::ops::RangeInclusive<f32>,
        &'static str,
        Knob,
    ); 6] = [
        ("From X", -500.0..=500.0, "%", |pose| &mut pose.x),
        ("From Y", -500.0..=500.0, "%", |pose| &mut pose.y),
        ("From scale", 0.0..=400.0, "%", |pose| &mut pose.scale),
        ("From angle", -360.0..=360.0, "°", |pose| {
            &mut pose.rotation
        }),
        ("From blur", 0.0..=200.0, "%", |pose| &mut pose.blur),
        ("From opacity", 0.0..=100.0, "%", |pose| &mut pose.opacity),
    ];
    for (label, range, suffix, knob) in knobs {
        let mut pose = part.pose;
        let value = *knob(&mut pose);
        if let Some(value) = plain_row(ui, rows, label, range, suffix, value, Home::Absent) {
            change(rows, &|part| *knob(&mut part.pose) = value);
        }
    }
    let presets = EasingPreset::ALL.map(|preset| (preset, preset.label()));
    if let Some(preset) = combo_optional(ui, rows, "Easing", &presets, part.easing.preset()) {
        change(rows, &|part| part.easing = preset.easing());
    }
    let edit = curve_editor(ui, part.easing, ui.available_width(), rows.config);
    rows.edits.drag.follow(&edit.start);
    rows.edits.drag.follow(&edit.finish);
    if let Some(easing) = edit.changed.filter(|_| rows.availability.is_enabled()) {
        change(rows, &|part| part.easing = easing);
    }
}

/// Ручка позы, из которой титр приходит или в которую уходит.
type Knob = fn(&mut TextPose) -> &mut f32;

fn show_cycle(ui: &mut Ui, rows: &mut TitleRows<'_, '_>, known: bool, cycle: Option<TextCycle>) {
    let none = ("None", None, known && cycle.is_none());
    let current = cycle.map(|cycle| cycle.kind);
    let kinds = CycleKind::ALL.map(|kind| (kind.label(), Some(kind), current == Some(kind)));
    if let Some(chosen) = chips(ui, rows, std::iter::once(none).chain(kinds)) {
        choose(rows, Slot::Loop, |motion| {
            motion.cycle = chosen.map(TextCycle::new);
        });
    }
    let Some(cycle) = cycle else {
        return;
    };
    ui.add_space(2.0);
    let change = |rows: &mut TitleRows<'_, '_>, change: &dyn Fn(&mut TextCycle)| {
        rows.change_motion(&|motion: &mut TextMotion| {
            if let Some(cycle) = &mut motion.cycle {
                change(cycle);
            }
        });
    };
    let usual = TextCycle::new(cycle.kind);
    if let Some(period) = seconds_row(
        ui,
        rows,
        "One cycle",
        cycle.period,
        0.1..=5.0,
        Some(usual.period),
    ) {
        change(rows, &|cycle| cycle.period = period);
    }
    if let Some(value) = plain_row(
        ui,
        rows,
        "Strength",
        0.0..=200.0,
        "%",
        cycle.strength,
        Home::At(usual.strength),
    ) {
        change(rows, &|cycle| cycle.strength = value);
    }
    if let Some(unit) = unit_row(ui, rows, cycle.unit) {
        change(rows, &|cycle| cycle.unit = unit);
    }
}

fn orders() -> [(MoveOrder, &'static str); 5] {
    MoveOrder::ALL.map(|order| (order, order.label()))
}

fn unit_row(ui: &mut Ui, rows: &TitleRows<'_, '_>, unit: TextUnit) -> Option<TextUnit> {
    let units = TextUnit::ALL.map(|unit| (unit, unit.label()));
    combo(ui, rows, "Animate by", &units, unit)
}

fn combo<T: Copy + PartialEq>(
    ui: &mut Ui,
    rows: &TitleRows<'_, '_>,
    label: &'static str,
    choices: &[(T, &'static str)],
    current: T,
) -> Option<T> {
    combo_optional(ui, rows, label, choices, Some(current))
}

/// Список значений; `None` — действующее значение своё, в списке его нет.
fn combo_optional<T: Copy + PartialEq>(
    ui: &mut Ui,
    rows: &TitleRows<'_, '_>,
    label: &'static str,
    choices: &[(T, &'static str)],
    current: Option<T>,
) -> Option<T> {
    let shown = choices.iter().find(|(value, _)| Some(*value) == current);
    let shown = shown.map_or("Custom", |(_, label)| label);
    let mut chosen = None;
    combo_row(ui, rows.config, label, shown, rows.availability, |menu| {
        for (value, label) in choices {
            let marked = Some(*value) == current;
            if menu_marked_row(menu, label, marked, rows.config).clicked() && !marked {
                chosen = Some(*value);
            }
        }
    });
    chosen
}

/// Числовая строка без ключей: у анимации появления своё время.
fn plain_row(
    ui: &mut Ui,
    rows: &mut TitleRows<'_, '_>,
    label: &'static str,
    range: std::ops::RangeInclusive<f32>,
    suffix: &'static str,
    value: f32,
    home: Home,
) -> Option<f32> {
    let spec = NumberRowSpec {
        label,
        id_salt: label,
        range,
        typed: TypedRange::AsSlider,
        suffix,
        decimals: 0,
        step: 1.0,
        scale: SliderScale::Linear,
        home,
    };
    let shown = super::super::selection_view::PropertyValue::Single(value);
    let drag = &mut rows.edits.drag;
    number_row(ui, rows.config, spec, shown, rows.availability, drag).value
}

fn seconds_row(
    ui: &mut Ui,
    rows: &mut TitleRows<'_, '_>,
    label: &'static str,
    value: Time,
    range: std::ops::RangeInclusive<f32>,
    home: Option<Time>,
) -> Option<Time> {
    let spec = NumberRowSpec {
        label,
        id_salt: label,
        range,
        typed: TypedRange::AsSlider,
        suffix: "s",
        decimals: 2,
        step: 0.05,
        scale: SliderScale::Linear,
        home: home.map_or(Home::Absent, |home| Home::At(home.as_secs_f64() as f32)),
    };
    let shown = super::super::selection_view::PropertyValue::Single(value.as_secs_f64() as f32);
    let drag = &mut rows.edits.drag;
    let row = number_row(ui, rows.config, spec, shown, rows.availability, drag);
    // Поле не выпускает число за пределы строки, поэтому время всегда существует.
    Time::try_from_secs_f64(f64::from(row.value?)).ok()
}

fn details_open(ui: &mut Ui, config: &AppConfig) -> bool {
    let id = egui::Id::new("title-motion-details");
    let mut open = ui.data(|kept| kept.get_temp(id)).unwrap_or(false);
    ui.horizontal(|row| {
        label_column(row, "Details", config);
        let label = if open { "Hide" } else { "Show" };
        if row.link(label).clicked() {
            open = !open;
        }
    });
    ui.data_mut(|kept| kept.insert_temp(id, open));
    open
}

/// Выбор из коротких названий в несколько рядов. Отдаёт нажатое.
fn chips<T: Copy>(
    ui: &mut Ui,
    rows: &TitleRows<'_, '_>,
    choices: impl Iterator<Item = (&'static str, T, bool)>,
) -> Option<T> {
    let mut chosen = None;
    let width = (ui.available_width() - GAP * (COLUMNS as f32 - 1.0)) / COLUMNS as f32;
    let choices: Vec<_> = choices.collect();
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = GAP;
        for line in choices.chunks(COLUMNS) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = GAP;
                for (label, value, selected) in line {
                    let selected = Selection::of(*selected);
                    if chip(ui, label, width, selected, rows.availability, rows.config) {
                        chosen = Some(*value);
                    }
                }
            });
        }
    });
    chosen
}

fn chip(
    ui: &mut Ui,
    label: &str,
    width: f32,
    selection: Selection,
    availability: Availability,
    config: &AppConfig,
) -> bool {
    let theme = &config.theme;
    let enabled = availability.is_enabled();
    let response = ui
        .add_enabled_ui(enabled, |ui| {
            ui.allocate_exact_size(Vec2::new(width, CHIP_HEIGHT), Sense::click())
                .1
        })
        .inner;
    response.widget_info(|| {
        WidgetInfo::selected(
            WidgetType::SelectableLabel,
            enabled,
            selection.is_selected(),
            label,
        )
    });
    let state = ControlState::of(&response, selection, availability);
    let (fill, edge) = if selection.is_selected() {
        (theme.surface_selected, theme.focus_ring)
    } else if response.hovered() {
        (theme.surface_hover, theme.border_control)
    } else {
        (theme.field_bg, theme.field_border)
    };
    let painter = ui.painter_at(response.rect);
    painter.rect(
        response.rect,
        CONTROL_RADIUS,
        fill,
        Stroke::new(1.0, edge),
        StrokeKind::Inside,
    );
    painter.text(
        response.rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(11.5),
        ControlStyle::tab_text(theme).text(state),
    );
    response.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Длительность из чужого файла бывает любой: показ анимации остаётся внутри клипа.
    #[test]
    fn a_sample_of_an_endless_animation_stays_inside_the_clip() {
        let endless = TextMove {
            duration: Time::from_ticks(i64::MAX),
            ..MovePreset::Fade.movement()
        };
        let motion = TextMotion {
            entrance: Some(endless),
            exit: Some(endless),
            ..TextMotion::default()
        };
        let clip = TimeRange::new(Time::from_ticks(10), Time::from_ticks(20)).unwrap();
        for slot in [Slot::In, Slot::Out] {
            assert_eq!(slot.sample(&motion, clip), clip);
        }
    }
}
