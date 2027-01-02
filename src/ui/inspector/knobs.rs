//! Ручки эффекта по их описанию: своя строка для каждого вида, складные группы, подсказки.
//!
//! Об отдельных эффектах здесь ничего не известно, поэтому эффект из чужой папки получает
//! такие же настройки, как встроенный.

use super::color_button::{Alpha, color_button};
use super::color_tools;
use super::keys::keyframe_controls;
use super::knob_owner::KnobOwner;
use super::lead;
use super::outside;
use super::rows::{
    Edits, FIELD_WIDTH, Home, NumberRowSpec, RIGHT_MARGIN, ROW_HEIGHT, combo_row, explain,
    key_slot, label_column, number_row_on, reset_beside,
};
use super::selection_view::PropertyValue;
use super::shape_knobs::{curve_row, form_row, gradient_row, grid_row};
use super::tool_pages::{mark, open_page};
use super::wheels::{self, scope_kind, tones_row};
use crate::config::AppConfig;
use crate::model::keyframe::KeyframeParameter;
use crate::theme::fonts;
use crate::widgets::chrome::{
    IconButtonSpec, SliderTrack, icon_button_with, report_button_accessibility, toggle_switch_with,
};
use crate::widgets::control::{Availability, Selection};
use crate::widgets::deed::{self, LeadsTo as _, Onward};
use crate::widgets::icons::IconKind;
use crate::widgets::menu::menu_marked_row;
use crate::widgets::number_field::{NumberEdit, NumberField, NumberSpec, NumberValue};
use crate::widgets::segmented::Mark;
use egui::{
    Align, Color32, Layout, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2, WidgetInfo, WidgetType,
};
use property::{
    Choice, ColorKnob, Interpolation, Knob, KnobKind, KnobValue, NumberKnob, Opacity, Precision,
    Unit, VectorKnob, VectorRole,
};

/// Имена и постоянные части ID полей вектора.
const AXES: [&str; 4] = ["X", "Y", "Z", "W"];
/// Поля вектора из четырёх чисел сжимаются до этой ширины.
pub(super) const NARROWEST_FIELD: f32 = 34.0;
const REROLL_BUTTON: f32 = 20.0;
const GROUP_ARROW: f32 = 4.0;
/// Группа для ручек, которые нужны редко: сначала она свёрнута.
pub(super) const RARE: &str = "More";

/// Чьи ручки рисуются и где лежат их правки.
pub(super) struct KnobPanel<'a> {
    pub(super) config: &'a AppConfig,
    pub(super) owner: KnobOwner<'a>,
    pub(super) availability: Availability,
    /// Ширина кадра проекта к его высоте.
    pub(super) frame_aspect: f32,
}

/// Что получилось от одной строки.
pub(super) struct Row {
    /// Новое значение, если его меняли.
    pub(super) edited: Option<KnobValue>,
    pub(super) key_slot: Rect,
}

pub(super) fn show(ui: &mut Ui, panel: &KnobPanel<'_>, edits: &mut Edits) {
    let names = panel.owner.leads_to();
    deed::leading(ui, names, |ui| show_sections(ui, panel, edits));
}

fn show_sections(ui: &mut Ui, panel: &KnobPanel<'_>, edits: &mut Edits) {
    let knobs = open_page(ui, panel, panel.owner.shown_knobs());
    for section in sections(knobs) {
        let title = section
            .title
            .filter(|title| !panel.owner.heads_group(title));
        let is_open = match title {
            Some(title) => {
                let first = if title == RARE || panel.owner.folds_groups() {
                    GroupAtFirst::Folded
                } else {
                    GroupAtFirst::Open
                };
                let middle = ui.cursor().top() + ROW_HEIGHT / 2.0;
                let is_open = group_header(ui, title, first, panel.config);
                let is_touched = |knob: &&Knob| holds_a_change(panel, knob);
                if !is_open && section.knobs.iter().any(is_touched) {
                    // Иначе изменённую ручку в свёрнутой группе не найти.
                    outside::dot(ui, panel.config, middle);
                    let place = Rect::from_center_size(
                        outside::dot_center(ui, middle),
                        Vec2::splat(GROUP_ARROW),
                    );
                    let id = ui.make_persistent_id(("knob-group-dot", title));
                    let name = format!("{title} has changes");
                    ui.interact(place, id, Sense::hover())
                        .widget_info(|| WidgetInfo::labeled(WidgetType::Other, true, &name));
                }
                is_open
            }
            None => true,
        };
        if is_open {
            for run in section.knobs.chunk_by(|a, b| stand_together(a, b)) {
                match run {
                    [first, ..] if matches!(first.kind(), KnobKind::Wheel(_)) => {
                        wheels::show(ui, panel, run, edits);
                    }
                    [first, ..] if matches!(first.kind(), KnobKind::Range(_)) => {
                        color_tools::ranges(ui, panel, run, edits);
                    }
                    [_, _, ..] => color_tools::graph(ui, panel, run, edits),
                    [knob] => show_knob(ui, panel, knob, edits),
                    [] => {}
                }
            }
        }
    }
}

/// Рисуются ли соседние ручки вместе: круги рядом, диапазоны под общими кружками, кривые одного
/// графика — на нём. Остальные стоят каждая своей строкой.
fn stand_together(left: &Knob, right: &Knob) -> bool {
    match (left.kind(), right.kind()) {
        (KnobKind::Wheel(_), KnobKind::Wheel(_)) | (KnobKind::Range(_), KnobKind::Range(_)) => true,
        (KnobKind::Curve(left), KnobKind::Curve(right)) => {
            left.graph().is_some() && left.graph() == right.graph()
        }
        _ => false,
    }
}

/// Ручки, которые стоят вместе; без названия — сами по себе.
#[derive(Debug, PartialEq)]
struct Section<'a> {
    title: Option<&'a str>,
    knobs: Vec<&'a Knob>,
}

/// Сначала ручки без группы, затем группы: всё, что стоит под заголовком, относится к нему.
/// Порядок групп — по первой ручке, даже если остальные описаны вперемешку с чужими.
fn sections(knobs: Vec<&Knob>) -> Vec<Section<'_>> {
    let mut sections = vec![Section {
        title: None,
        knobs: Vec::new(),
    }];
    for knob in knobs {
        let title = knob.group();
        let started = sections.iter_mut().find(|section| section.title == title);
        match started {
            Some(section) => section.knobs.push(knob),
            None => sections.push(Section {
                title,
                knobs: vec![knob],
            }),
        }
    }
    sections
}

/// Какой группа стоит, пока её не трогали.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum GroupAtFirst {
    Open,
    /// Тонкости сами наружу не лезут.
    Folded,
}

/// Заголовок группы. Отдаёт, раскрыта ли она; помнит это до закрытия программы.
pub(super) fn group_header(
    ui: &mut Ui,
    title: &str,
    first: GroupAtFirst,
    config: &AppConfig,
) -> bool {
    let id = ui.make_persistent_id(("knob-group", title));
    let is_folded_at_first = first == GroupAtFirst::Folded;
    let was_folded = ui
        .data(|kept| kept.get_temp::<bool>(id))
        .unwrap_or(is_folded_at_first);
    let size = Vec2::new(ui.available_width() - RIGHT_MARGIN, ROW_HEIGHT);
    let (place, _) = ui.allocate_exact_size(size, Sense::hover());
    let response = ui.interact(place, id, Sense::click());
    let is_folded = was_folded != response.clicked();
    ui.data_mut(|kept| kept.insert_temp(id, is_folded));
    let color = if response.hovered() || response.has_focus() {
        config.theme.text_primary
    } else {
        config.theme.text_secondary
    };
    let middle = Pos2::new(place.left() + GROUP_ARROW, place.center().y);
    let tip = if is_folded { Vec2::X } else { Vec2::Y };
    let side = tip.rot90() * GROUP_ARROW;
    let points = vec![
        middle + tip * GROUP_ARROW * 0.6,
        middle - tip * GROUP_ARROW * 0.6 + side,
        middle - tip * GROUP_ARROW * 0.6 - side,
    ];
    let arrow = Shape::convex_polygon(points, color, Stroke::NONE);
    ui.painter().add(arrow);
    let text = place.with_min_x(place.left() + GROUP_ARROW * 4.0);
    let layout = Layout::left_to_right(Align::Center);
    ui.scope_builder(egui::UiBuilder::new().max_rect(text).layout(layout), |ui| {
        ui.add(egui::Label::new(fonts::strong(title, 12.0, color)).selectable(false));
    });
    let action = if is_folded { "Show" } else { "Hide" };
    let label = format!("{action} {title} settings");
    report_button_accessibility(&response, Availability::enabled(), &label);
    let _ = response.stays_here();
    !is_folded
}

pub(super) fn show_knob(ui: &mut Ui, panel: &KnobPanel<'_>, knob: &Knob, edits: &mut Edits) {
    let KnobPanel {
        config,
        owner,
        availability,
        ..
    } = *panel;
    let key = knob.id();
    let Some(value) = owner.value(key) else {
        return;
    };
    let parameter = owner.keyed(key);
    // Ручку, которую целиком решает другая, крутить незачем. Настройка самой связи доступна.
    let free = match (owner.keyed_selection(), parameter) {
        (Some(selection), Some(parameter)) => {
            lead::availability(selection, parameter, availability)
        }
        _ => availability,
    };
    let own = KnobPanel {
        availability: free,
        ..*panel
    };
    let panel = &own;
    let top_left = ui.cursor().min;
    let onward = Onward::from_here(ui);
    // Имена ручек могут совпасть, постоянные имена — нет.
    let shown = ui.push_id(key.as_str(), |ui| match (knob.kind(), value) {
        (KnobKind::Number(number), KnobValue::Number(value)) => {
            Some(number_knob(ui, panel, knob, number, value, edits))
        }
        (KnobKind::Flag { .. }, KnobValue::Flag(on)) => Some(flag_row(ui, panel, knob, on)),
        (KnobKind::Choice(choice), KnobValue::Choice(current)) => {
            Some(choice_row(ui, panel, knob, choice, current))
        }
        (KnobKind::Color(color), KnobValue::Color(current)) => {
            Some(color_row(ui, panel, knob, *color, current, edits))
        }
        (KnobKind::Curve(limits), KnobValue::Curve(curve)) => {
            Some(curve_row(ui, panel, knob, limits, &curve, edits))
        }
        (KnobKind::Gradient(colours), KnobValue::Gradient(gradient)) => {
            Some(gradient_row(ui, panel, knob, colours, &gradient, edits))
        }
        (KnobKind::Grid(limits), KnobValue::Grid(grid)) => {
            Some(grid_row(ui, panel, knob, limits, &grid, edits))
        }
        (KnobKind::Tones(tones), KnobValue::Vector2(borders)) => {
            Some(tones_row(ui, panel, knob, tones, borders, edits))
        }
        (KnobKind::Range(range), KnobValue::Vector4(value)) => Some(color_tools::range_rows(
            ui, panel, knob, range, value, edits,
        )),
        (KnobKind::Warper(_), KnobValue::Grid(grid)) => {
            Some(color_tools::warper(ui, panel, knob, &grid, edits))
        }
        (KnobKind::Form(form), KnobValue::Form(current)) => {
            Some(form_row(ui, panel, knob, form, &current))
        }
        (KnobKind::Vector(vector), value) => vector_row(ui, panel, knob, vector, value, edits),
        // Значение другого вида документ не принимает.
        _ => None,
    });
    let Some(Row { edited, key_slot }) = shown.inner else {
        return;
    };
    let is_changed = mark(panel, knob) == Mark::Changed;
    if is_changed && owner.belongs_to_copy() && !is_led(owner, parameter) {
        outside::dot(ui, config, key_slot.center().y);
    }
    let sends_home = is_changed
        && !resets_in_title(knob.kind())
        && reset_beside(ui, config, key_slot, knob.name(), free);
    let label = Pos2::new(top_left.x, key_slot.center().y);
    match (owner.keyed_selection(), parameter) {
        (Some(selection), Some(parameter)) => {
            let named = (parameter, knob);
            outside::explain_knob(ui, config, selection, named, label, &mut edits.ready);
        }
        _ => explain(ui, knob, label, config),
    }
    edits.commands.extend(if sends_home {
        owner.send_home(knob)
    } else {
        edited.and_then(|value| owner.set(key, value))
    });
    if let Some(selection) = owner.keyed_selection()
        && let Some(parameter) = parameter
        && knob.interpolation() != Interpolation::Never
    {
        keyframe_controls(
            ui,
            config,
            selection,
            parameter,
            key_slot,
            availability,
            edits,
        );
    }
    // Подписи двух ручек бывают одинаковы, а постоянное имя у каждой своё.
    onward.belongs_to(ui, [key.as_str()]);
}

/// Ведёт ли ручку другая: тогда место перед названием занимает цепочка.
/// Стоит ли ручка не так, как у новой, или её ведёт другая.
fn holds_a_change(panel: &KnobPanel<'_>, knob: &Knob) -> bool {
    let parameter = panel.owner.keyed(knob.id());
    mark(panel, knob) == Mark::Changed || is_led(panel.owner, parameter)
}

fn is_led(owner: KnobOwner<'_>, parameter: Option<KeyframeParameter>) -> bool {
    let clip = owner.keyed_selection().and_then(|all| all.single_clip());
    let lead = clip.zip(parameter).map(|(clip, knob)| clip.lead(knob));
    lead.flatten().is_some()
}

/// У этих ручек название стоит над редактором отдельной строкой, и сброс стоит рядом с ним.
const fn resets_in_title(kind: &KnobKind) -> bool {
    matches!(
        kind,
        KnobKind::Curve(_) | KnobKind::Range(_) | KnobKind::Warper(_)
    )
}

fn number_knob(
    ui: &mut Ui,
    panel: &KnobPanel<'_>,
    knob: &Knob,
    number: &NumberKnob,
    value: f32,
    edits: &mut Edits,
) -> Row {
    if number.precision() == Precision::Seed {
        return seed_row(ui, panel, knob, number, value, edits);
    }
    // Сброс у ручек любого вида один, его рисует `show_knob`.
    let spec = NumberRowSpec::described(knob, number, Home::Absent);
    let shown = PropertyValue::Single(value);
    let availability = panel.availability;
    let track = number.colors().map_or(SliderTrack::Filled, |ends| {
        SliderTrack::Colors(ends.map(|[red, green, blue, _]| {
            let [red, green, blue] = [red, green, blue].map(|part| (part * 255.0).round() as u8);
            Color32::from_rgb(red, green, blue)
        }))
    });
    let config = panel.config;
    let drag = &mut edits.drag;
    let row = number_row_on(ui, config, spec, track, shown, availability, drag);
    if row.is_dragged && knob.scope().is_some() {
        edits.scope = knob.scope().map(scope_kind);
    }
    Row {
        edited: row.value.map(KnobValue::Number),
        key_slot: row.key_slot,
    }
}

/// Строка «подпись и то, что справа»; место под ключ — как у числовых строк.
pub(super) fn plain_row<T>(
    ui: &mut Ui,
    panel: &KnobPanel<'_>,
    knob: &Knob,
    control: impl FnOnce(&mut Ui) -> T,
) -> (T, Rect) {
    let line = ui.horizontal(|line| {
        line.set_width(line.available_width());
        let right = line.max_rect().right();
        label_column(line, knob.name(), panel.config);
        (control(line), right)
    });
    let (answer, right) = line.inner;
    (answer, key_slot(right, line.response.rect.center().y))
}

fn flag_row(ui: &mut Ui, panel: &KnobPanel<'_>, knob: &Knob, on: bool) -> Row {
    let (clicked, key_slot) = plain_row(ui, panel, knob, |line| {
        let state = Selection::of(on);
        toggle_switch_with(line, state, knob.name(), panel.availability, panel.config).clicked()
    });
    Row {
        edited: clicked.then_some(KnobValue::Flag(!on)),
        key_slot,
    }
}

fn choice_row(
    ui: &mut Ui,
    panel: &KnobPanel<'_>,
    knob: &Knob,
    choice: &Choice,
    current: property::Id,
) -> Row {
    let (chosen, key_slot) = choice_menu(ui, panel, knob, choice, current);
    Row {
        edited: chosen.map(KnobValue::Choice),
        key_slot,
    }
}

/// Список вариантов: выбранный сейчас и место под ключ.
pub(super) fn choice_menu(
    ui: &mut Ui,
    panel: &KnobPanel<'_>,
    knob: &Knob,
    choice: &Choice,
    current: property::Id,
) -> (Option<property::Id>, Rect) {
    let config = panel.config;
    let shown = choice
        .option(current)
        .map_or("", |option| option.name.as_str());
    let mut chosen = None;
    let row = combo_row(ui, config, knob.name(), shown, panel.availability, |menu| {
        for option in choice.options() {
            let is_current = option.id == current;
            if menu_marked_row(menu, &option.name, is_current, config).clicked() {
                chosen = (!is_current).then_some(option.id);
            }
        }
    });
    (chosen, key_slot(row.right(), row.center().y))
}

fn color_row(
    ui: &mut Ui,
    panel: &KnobPanel<'_>,
    knob: &Knob,
    color: ColorKnob,
    current: [f32; 4],
    edits: &mut Edits,
) -> Row {
    let alpha = match color.opacity() {
        Opacity::Solid => Alpha::Opaque,
        Opacity::Adjustable => Alpha::OnlyBlend,
    };
    // Палитра показывает 256 ступеней. Пока цвет не тронут, точное значение остаётся в документе.
    let [red, green, blue, opacity] = current.map(|part| (part.clamp(0.0, 1.0) * 255.0) as u8);
    let shown = Color32::from_rgba_unmultiplied(red, green, blue, opacity);
    let (picked, key_slot) = plain_row(ui, panel, knob, |line| {
        color_button(
            line,
            knob.name(),
            shown,
            alpha,
            panel.availability,
            &mut edits.drag,
        )
    });
    Row {
        edited: picked.map(|color| {
            let parts = color.to_srgba_unmultiplied();
            KnobValue::Color(parts.map(|part| f32::from(part) / 255.0))
        }),
        key_slot,
    }
}

/// Поля вектора в одну строку. Место на картинке показывается в процентах её сторон.
fn vector_row(
    ui: &mut Ui,
    panel: &KnobPanel<'_>,
    knob: &Knob,
    vector: &VectorKnob,
    value: KnobValue,
    edits: &mut Edits,
) -> Option<Row> {
    let mut parts = value.vector()?.to_vec();
    let (scale, suffix, decimals, step) = match vector.role() {
        VectorRole::Point => (100.0, "%", 1, 0.5),
        // Пиксели правят целыми, а множители — сотыми долями.
        VectorRole::Plain if vector.unit() == Unit::Pixels => (1.0, "", 0, 1.0),
        VectorRole::Plain => (1.0, vector.unit().suffix(), 2, 0.01),
    };
    let limits = vector.limits();
    let (changed, key_slot) = plain_row(ui, panel, knob, |line| {
        let count = parts.len() as f32;
        let gaps = line.spacing().item_spacing.x * (count - 1.0);
        let width = (line.available_width() - RIGHT_MARGIN - gaps) / count;
        let mut changed = false;
        for (part, axis) in parts.iter_mut().zip(AXES) {
            let label = format!("{} {axis}", knob.name());
            let spec = NumberSpec::new(axis, &label)
                .suffix(suffix)
                .range(f64::from(limits.least * scale)..=f64::from(limits.most * scale))
                .step(step)
                .decimals(decimals)
                .width(width.clamp(NARROWEST_FIELD, FIELD_WIDTH));
            let shown = NumberValue::Single(f64::from(*part * scale));
            let field = NumberField::new(spec, shown, panel.config).show(line, panel.availability);
            edits.drag.follow(&field.response);
            if let NumberEdit::Changed(number) = field.edit {
                *part = number as f32 / scale;
                changed = true;
            }
        }
        changed
    });
    Some(Row {
        edited: if changed {
            value.with_vector(&parts)
        } else {
            None
        },
        key_slot,
    })
}

/// Зерно случайности: ползунок ему не нужен, соседние числа ничем не похожи.
fn seed_row(
    ui: &mut Ui,
    panel: &KnobPanel<'_>,
    knob: &Knob,
    number: &NumberKnob,
    value: f32,
    edits: &mut Edits,
) -> Row {
    let limits = number.limits();
    let (edited, key_slot) = plain_row(ui, panel, knob, |line| {
        let spec = NumberSpec::new("seed", knob.name())
            .range(f64::from(limits.least)..=f64::from(limits.most))
            .width(FIELD_WIDTH);
        let shown = NumberValue::Single(f64::from(value));
        let field = NumberField::new(spec, shown, panel.config).show(line, panel.availability);
        edits.drag.follow(&field.response);
        let hint = format!("New {}", knob.name().to_lowercase());
        let button = IconButtonSpec {
            size: REROLL_BUTTON,
            kind: IconKind::Dice,
            color: panel.config.theme.text_secondary,
            selection: Selection::Normal,
            tooltip: &hint,
        };
        if icon_button_with(line, button, panel.availability, panel.config).clicked() {
            return Some(another_seed(value, limits.most));
        }
        match field.edit {
            NumberEdit::Changed(typed) => Some(typed as f32),
            _ => None,
        }
    });
    Row {
        edited: edited.map(KnobValue::Number),
        key_slot,
    }
}

/// Следующее зерно, непохожее на прежнее. Порядок всегда один и тот же, поэтому правка
/// повторяется одинаково.
fn another_seed(current: f32, most: f32) -> f32 {
    // Полный цикл: шаг взаимно прост с числом зёрен, и вариант не повторится, пока не пройдут все.
    const STRIDE: u32 = 618_033;
    let count = most as u32 + 1;
    ((current as u32 + STRIDE) % count) as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::sample_effect;

    #[test]
    fn a_group_keeps_its_knobs_together_below_the_rest() {
        let effect = sample_effect();
        let knobs = effect.knobs();
        let mut mixed: Vec<&Knob> = knobs.iter().collect();
        // Ручка группы, описанная последней, всё равно встаёт к своим.
        let tint = mixed.remove(
            knobs
                .iter()
                .position(|knob| knob.name() == "Color")
                .unwrap(),
        );
        mixed.push(tint);
        let sections = sections(mixed);
        let [alone, streak] = &sections[..] else {
            panic!("в образце одна группа: {sections:?}");
        };
        assert_eq!((alone.title, streak.title), (None, Some("Streak")));
        let names: Vec<_> = streak.knobs.iter().map(|knob| knob.name()).collect();
        assert_eq!(names, ["Length", "Color"]);
        assert_eq!(alone.knobs.len(), knobs.len() - 2);
    }

    #[test]
    fn seeds_do_not_repeat_and_stay_within_limits() {
        let mut seen = std::collections::HashSet::new();
        let mut seed = 0.0;
        for _ in 0..10_000 {
            assert!((0.0..=999_999.0).contains(&seed));
            assert!(seen.insert(seed as u32));
            seed = another_seed(seed, 999_999.0);
        }
    }
}
