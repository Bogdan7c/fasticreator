//! Готовые кривые скорости: плитка показывает форму, щелчок ставит её на клип.
use crate::config::AppConfig;
use crate::model::{
    project::ClipMotion,
    speed_curve::{Focus, SPEED_RANGE, SpeedPreset},
    time::{TICKS_PER_SECOND, Time, TimeSpan},
};
use crate::theme::shape::CONTROL_RADIUS;
use crate::widgets::control::Availability;
use egui::{Align2, FontId, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, WidgetInfo};
use egui::{UiBuilder, WidgetType};

const COLUMNS: usize = 3;
const TILE_HEIGHT: f32 = 50.0;
const GAP: f32 = 6.0;
const LABEL_HEIGHT: f32 = 16.0;
const CURVE_MARGIN: Vec2 = Vec2::new(10.0, 7.0);
const CURVE_POINTS: u32 = 40;
/// Плитка рисует кривую на материале такой длины: форма от неё не зависит.
const SAMPLE: Time = Time::from_ticks(TICKS_PER_SECOND * 10);

/// Плитки кривых. Отдаёт ту, по которой щёлкнули.
pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    availability: Availability,
) -> Option<SpeedPreset> {
    let mut chosen = None;
    let width = (ui.available_width() - GAP * (COLUMNS as f32 - 1.0)) / COLUMNS as f32;
    for row in SpeedPreset::ALL.chunks(COLUMNS) {
        ui.horizontal(|line| {
            line.spacing_mut().item_spacing.x = GAP;
            for preset in row {
                if tile(line, *preset, width, availability, config) {
                    chosen = Some(*preset);
                }
            }
        });
    }
    chosen
}

fn tile(
    ui: &mut Ui,
    preset: SpeedPreset,
    width: f32,
    availability: Availability,
    config: &AppConfig,
) -> bool {
    let enabled = availability.is_enabled();
    let builder = if enabled {
        UiBuilder::new()
    } else {
        UiBuilder::new().disabled()
    };
    ui.scope_builder(builder, |ui| {
        let (place, response) =
            ui.allocate_exact_size(Vec2::new(width, TILE_HEIGHT), Sense::click());
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, preset.label()));
        let theme = &config.theme;
        let (fill, edge, curve) = if response.hovered() || response.has_focus() {
            (theme.surface_hover, theme.border_control, theme.accent)
        } else {
            (theme.field_bg, theme.field_border, theme.text_primary)
        };
        let painter = ui.painter_at(place);
        painter.rect(
            place,
            CONTROL_RADIUS,
            fill,
            Stroke::new(1.0, edge),
            StrokeKind::Inside,
        );
        let picture = Rect::from_min_max(
            place.min,
            Pos2::new(place.right(), place.bottom() - LABEL_HEIGHT),
        );
        let points = curve_points(preset, picture.shrink2(CURVE_MARGIN));
        painter.add(Shape::line(points, Stroke::new(1.5, curve)));
        painter.text(
            Pos2::new(place.center().x, place.bottom() - LABEL_HEIGHT / 2.0 - 1.0),
            Align2::CENTER_CENTER,
            preset.label(),
            FontId::proportional(10.0),
            theme.text_secondary,
        );
        let clicked = response.clicked();
        match availability.reason() {
            Some(reason) => response.on_disabled_hover_text(reason),
            None => response.on_hover_text(preset.description()),
        };
        clicked
    })
    .inner
}

/// Скорость по ходу клипа, как на линии: слева направо время зрителя, выше — быстрее.
fn curve_points(preset: SpeedPreset, area: Rect) -> Vec<Pos2> {
    let material = TimeSpan::new(Time::ZERO, SAMPLE);
    let curve = preset.curve(material, ClipMotion::Forward, Focus::Middle);
    let length = curve.length_between(Time::ZERO, SAMPLE).ticks() as f64;
    let (slowest, fastest) = (SPEED_RANGE.start().log10(), SPEED_RANGE.end().log10());
    (0..=CURVE_POINTS)
        .map(|step| {
            let share = step as f32 / CURVE_POINTS as f32;
            let passed = Time::from_ticks((length * f64::from(share)) as i64);
            let speed = curve.speed_at(curve.advance(Time::ZERO, passed)) as f32;
            let level = (speed.log10() - slowest) / (fastest - slowest);
            Pos2::new(
                area.left() + area.width() * share,
                area.bottom() - area.height() * level,
            )
        })
        .collect()
}
