//! Инструменты цвета: кривые на общем графике, диапазоны оттенков и круг с сеткой.
use super::{
    knobs::{KnobPanel, Row, show_knob},
    rows::{
        Edits, Home, NumberRowSpec, ROW_HEIGHT, TypedRange, WIDE_MARGIN, key_slot, number_row_on,
    },
    selection_view::PropertyValue,
    tool_pages::{choose, chosen, mark, switch},
    wheels::scope_kind,
};
use crate::{
    theme::fonts,
    widgets::{
        chrome::{IconButtonSpec, SliderScale, SliderTrack, icon_button_with},
        control::Selection,
        icons::IconKind,
        segmented::Mark,
        shapes::{ShapeEdit, color_warper, hue_color},
        swatches::{Swatch, swatches},
    },
};
use egui::{Align, Color32, Layout, Ui, Vec2};
use property::{Curve, Grid, Knob, KnobKind, KnobValue, RangeKnob};

const RESET: f32 = 18.0;
/// На сколько вправо и влево по кругу оттенков смотрят концы ползунка оттенка: туда правка и ведёт.
const HUE_ENDS: f32 = 0.125;

/// Кривые с одним именем графика: переключатель и один график на всех.
pub(super) fn graph(ui: &mut Ui, panel: &KnobPanel<'_>, knobs: &[&Knob], edits: &mut Edits) {
    let width = ui.available_width() - WIDE_MARGIN;
    if let Some(open) = switch(ui, panel, knobs, width) {
        show_knob(ui, panel, open, edits);
    }
}

/// Кривые того же графика, которые что-то меняют.
pub(super) fn beside(panel: &KnobPanel<'_>, shown: &Knob) -> Vec<(Curve, Option<Color32>)> {
    let graph = |knob: &Knob| match knob.kind() {
        KnobKind::Curve(curve) => curve.graph().map(str::to_owned),
        _ => None,
    };
    let Some(name) = graph(shown) else {
        return Vec::new();
    };
    let knobs = panel.owner.knobs().iter();
    knobs
        .filter(|knob| knob.id() != shown.id() && graph(knob).as_deref() == Some(&name))
        .filter(|knob| mark(panel, knob) == Mark::Changed)
        .filter_map(|knob| match (panel.owner.value(knob.id())?, knob.kind()) {
            (KnobValue::Curve(curve), KnobKind::Curve(kind)) => {
                Some((curve, kind.color().map(line_color)))
            }
            _ => None,
        })
        .collect()
}

pub(super) fn line_color([red, green, blue, _]: [f32; 4]) -> Color32 {
    let [red, green, blue] = [red, green, blue].map(|part| (part * 255.0).round() as u8);
    Color32::from_rgb(red, green, blue)
}

/// Название во всю ширину, рядом сброс, справа место под ключ. Отдаёт заводское значение, если
/// ручку сбросили.
pub(super) fn title_row(
    ui: &mut Ui,
    panel: &KnobPanel<'_>,
    knob: &Knob,
) -> (Option<KnobValue>, egui::Rect) {
    let (config, theme) = (panel.config, &panel.config.theme);
    let size = Vec2::new(ui.available_width(), ROW_HEIGHT);
    let layout = Layout::left_to_right(Align::Center);
    let line = ui.allocate_ui_with_layout(size, layout, |line| {
        line.set_min_size(size);
        let name = fonts::strong(knob.name(), 12.0, theme.text_primary);
        line.add(egui::Label::new(name).selectable(false))
            .on_hover_text(knob.about());
        if mark(panel, knob) == Mark::None {
            return None;
        }
        let hint = format!("Reset {}", knob.name());
        let button = IconButtonSpec {
            size: RESET,
            kind: IconKind::Reset,
            color: theme.text_secondary,
            selection: Selection::Normal,
            tooltip: &hint,
        };
        let is_clicked = icon_button_with(line, button, panel.availability, config).clicked();
        is_clicked.then(|| panel.owner.home(knob))
    });
    let place = line.response.rect;
    let key_slot = key_slot(ui.max_rect().right(), place.center().y);
    (line.inner, key_slot)
}

/// Диапазоны: кружки цветов, под ними ползунки выбранного.
pub(super) fn ranges(ui: &mut Ui, panel: &KnobPanel<'_>, knobs: &[&Knob], edits: &mut Edits) {
    let place_of = |knob: &Knob| match panel.owner.value(knob.id()) {
        Some(KnobValue::Vector4([place, ..])) => place,
        _ => 0.0,
    };
    let Some(open) = chosen(ui.ctx(), knobs) else {
        return;
    };
    let choices: Vec<_> = knobs
        .iter()
        .map(|knob| Swatch {
            value: knob.id(),
            label: knob.name(),
            color: hue_color(place_of(knob)),
            mark: mark(panel, knob),
        })
        .collect();
    let mut id = open.id();
    ui.allocate_ui(Vec2::new(ui.available_width() - WIDE_MARGIN, 0.0), |line| {
        swatches(line, &choices, &mut id, panel.config)
    });
    if id != open.id() {
        choose(ui.ctx(), knobs, id);
    }
    if let Some(open) = chosen(ui.ctx(), knobs) {
        show_knob(ui, panel, open, edits);
    }
}

/// Ползунки одного диапазона.
pub(super) fn range_rows(
    ui: &mut Ui,
    panel: &KnobPanel<'_>,
    knob: &Knob,
    range: &RangeKnob,
    value: [f32; 4],
    edits: &mut Edits,
) -> Row {
    let (reset, key_slot) = title_row(ui, panel, knob);
    let [place, ..] = value;
    let own = hue_color(place);
    let theme = &panel.config.theme;
    let (dark, light) = (theme.lane_bg, theme.slider_knob);
    let gray = dark.lerp_to_gamma(light, 0.5);
    let places = range.places();
    // Проценты вправо и влево от нетронутого цвета, а середина — градусы круга оттенков.
    let rows = [
        (
            1,
            "Hue",
            "%",
            100.0,
            [-1.0, 1.0],
            [place - HUE_ENDS, place + HUE_ENDS].map(hue_color),
        ),
        (2, "Saturation", "%", 100.0, [-1.0, 1.0], [gray, own]),
        (
            3,
            "Brightness",
            "%",
            100.0,
            [-1.0, 1.0],
            [dark, own.lerp_to_gamma(light, 0.6)],
        ),
        (
            0,
            "Center",
            "°",
            360.0,
            [places.least, places.most],
            [places.least, places.most].map(hue_color),
        ),
    ];
    let home = match panel.owner.home(knob) {
        KnobValue::Vector4(home) => home,
        _ => value,
    };
    let mut next = value;
    for (part, label, suffix, scale, [least, most], ends) in rows {
        let spec = NumberRowSpec {
            label,
            id_salt: label,
            range: least * scale..=most * scale,
            typed: TypedRange::AsSlider,
            suffix,
            decimals: 0,
            step: 1.0,
            scale: SliderScale::Linear,
            home: Home::At(home[part] * scale),
        };
        let shown = PropertyValue::Single(value[part] * scale);
        let track = SliderTrack::Colors(ends);
        let drag = &mut edits.drag;
        let row = number_row_on(
            ui,
            panel.config,
            spec,
            track,
            shown,
            panel.availability,
            drag,
        );
        if let Some(changed) = row.value {
            next[part] = changed / scale;
        }
        if row.is_dragged {
            edits.scope = knob.scope().map(scope_kind).or(edits.scope);
        }
    }
    let changed = (next != value).then_some(KnobValue::Vector4(next));
    Row {
        edited: reset.or(changed),
        key_slot,
    }
}

/// Круг цвета с сеткой.
pub(super) fn warper(
    ui: &mut Ui,
    panel: &KnobPanel<'_>,
    knob: &Knob,
    grid: &Grid,
    edits: &mut Edits,
) -> Row {
    let (reset, key_slot) = title_row(ui, panel, knob);
    let edit = below(ui, |ui| {
        color_warper(ui, knob.name(), grid, panel.availability, panel.config)
    });
    follow(&edit, knob, edits);
    Row {
        edited: reset.or(edit.changed.map(KnobValue::Grid)),
        key_slot,
    }
}

/// Жест редактора входит в общую отмену, а пока он идёт, виден прибор ручки.
pub(super) fn follow<T>(edit: &ShapeEdit<T>, knob: &Knob, edits: &mut Edits) {
    edits.drag.follow(&edit.response);
    if edit.response.is_pointer_button_down_on() {
        edits.scope = knob.scope().map(scope_kind).or(edits.scope);
    }
}

/// Редактор на всю ширину панели, кроме поля справа.
pub(super) fn below<T>(ui: &mut Ui, editor: impl FnOnce(&mut Ui) -> ShapeEdit<T>) -> ShapeEdit<T> {
    let width = ui.available_width() - WIDE_MARGIN;
    let shown = ui.vertical(|ui| {
        ui.set_width(width);
        editor(ui)
    });
    shown.inner
}
