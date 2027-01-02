//! Заголовок панели: что показывать, держать ли края клипа, какая у ключей плавность.
use super::{LaneContext, ends, place_in};
use crate::widgets::deed::{self, LeadsTo as _};
use crate::{
    config::AppConfig,
    editor::{EditorAction, EditorCommand},
    model::{
        ids::ClipId,
        keyframe::{Graph, KeyframeParameter, OtherHandle, Pull, ShownKey, Whisker},
        project::Clip,
        time::Time,
    },
    state::{
        UiState,
        key_desk::{CurveKind, KeyView},
        player::TransportAction,
    },
    ui::timeline::TimelineAction,
    widgets::{
        chrome::toggle_switch_with,
        control::{Availability, Selection},
        number_field::{NumberEdit, NumberField, NumberSpec, NumberValue},
        segmented::segmented,
    },
};
use egui::{
    Align, Align2, Color32, FontId, Layout, Pos2, Rect, Sense, Stroke, Ui, Vec2, WidgetInfo,
    WidgetType,
};

const SWITCH_WIDTH: f32 = 116.0;
const FIELD_WIDTH: f32 = 52.0;
/// Место под название панели и под стрелки у правого края.
const TITLE_WIDTH: f32 = 110.0;
const ARROWS_WIDTH: f32 = 90.0;

/// Название панели с треугольником: щелчок закрывает её.
pub(super) fn title(ui: &mut Ui, header: Rect, state: &mut UiState, config: &AppConfig) {
    let width = header.width().min(TITLE_WIDTH);
    let toggle = Rect::from_min_size(header.min, Vec2::new(width, header.height()));
    let id = ui.make_persistent_id("timeline_keyframe_lanes_toggle");
    let response = ui.interact(toggle, id, Sense::click());
    let color = config.theme.text_primary;
    let middle = toggle.center().y;
    paint_disclosure(
        ui.painter(),
        Pos2::new(toggle.left() + 14.0, middle),
        state.timeline.keys.is_open(),
        color,
    );
    ui.painter().text(
        Pos2::new(toggle.left() + 24.0, middle),
        Align2::LEFT_CENTER,
        "Keyframes",
        FontId::proportional(12.0),
        color,
    );
    let hint = "Show or hide the keyframe panel";
    if response.on_hover_text(hint).clicked() {
        state.toggle_key_panel();
    }
}

/// Переключатели и поля для выбранного клипа.
pub(super) fn tools(
    ui: &mut Ui,
    header: Rect,
    state: &mut UiState,
    actions: &mut Vec<TimelineAction>,
    context: &LaneContext<'_>,
) {
    let place = Rect::from_min_max(
        Pos2::new(header.left() + TITLE_WIDTH, header.top()),
        Pos2::new(header.right() - ARROWS_WIDTH, header.bottom()),
    );
    if !place.is_positive() {
        return;
    }
    let config = context.config;
    let mut row = place_in(ui, place);
    row.horizontal_centered(|row| {
        row.spacing_mut().item_spacing.x = 8.0;
        let switch = |row: &mut Ui, show: &mut dyn FnMut(&mut Ui)| {
            let size = Vec2::new(SWITCH_WIDTH, header.height());
            row.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |cell| {
                show(cell);
            });
        };
        let desk = &mut state.timeline.keys;
        let views = [(KeyView::Keys, "Keys"), (KeyView::Curves, "Curves")];
        switch(row, &mut |cell| {
            segmented(cell, &views, &mut desk.view, config);
        });
        if desk.view == KeyView::Curves {
            let kinds = [(CurveKind::Value, "Value"), (CurveKind::Speed, "Speed")];
            switch(row, &mut |cell| {
                segmented(cell, &kinds, &mut desk.curve, config);
            });
        }
        let availability = if context.locked {
            Availability::disabled("This track is locked.")
        } else {
            Availability::enabled()
        };
        let is_on = context.ends.is_some() || ends::is_asked(context.clip);
        let kept = Selection::of(is_on);
        let label = "Keep ends";
        let toggled = toggle_switch_with(row, kept, label, availability, config)
            .leads_to(&["clip.set_ends"])
            .on_hover_text(
                "When the clip gets longer or shorter, its entrance and exit keep their speed",
            );
        row.colored_label(config.theme.text_secondary, label);
        if toggled.clicked() {
            let ends = ends::switched(context.clip, is_on);
            let clip = context.clip.id();
            actions.push(EditorAction::Command(EditorCommand::SetClipEnds { clip, ends }).into());
        }
        if state.timeline.keys.view == KeyView::Curves {
            reach_field(
                row,
                Whisker::Arriving,
                state,
                availability,
                actions,
                context,
            );
            reach_field(row, Whisker::Leaving, state, availability, actions, context);
        }
    });
}

/// Сколько процентов отрезка занимает плавность выбранных ключей с одной стороны.
fn reach_field(
    row: &mut Ui,
    side: Whisker,
    state: &UiState,
    availability: Availability,
    actions: &mut Vec<TimelineAction>,
    context: &LaneContext<'_>,
) {
    let clip = context.clip;
    let selected = state.timeline.keys.selected().iter();
    let chosen: Vec<Reached> = selected
        .filter(|key| key.clip == clip.id())
        .filter_map(|key| {
            let graph = Graph::of(clip.keyframe_track(key.parameter)?);
            let index = graph.index_of(key.at)?;
            let reach = graph.reach(index, side)?;
            Some((key.parameter, graph, index, reach))
        })
        .collect();
    let Some((_, _, _, first)) = chosen.first() else {
        return;
    };
    let percent = |reach: f64| (reach * 100.0).round();
    let is_one = chosen.iter().all(|one| percent(one.3) == percent(*first));
    let value = if is_one {
        NumberValue::Single(percent(*first))
    } else {
        NumberValue::Mixed
    };
    let (id, name, hint) = match side {
        Whisker::Arriving => (
            "ease-in",
            "In",
            "How long the value slows down into the key",
        ),
        Whisker::Leaving => (
            "ease-out",
            "Out",
            "How long the value speeds up from the key",
        ),
    };
    row.colored_label(context.config.theme.text_secondary, name)
        .on_hover_text(hint);
    let spec = NumberSpec::new(id, name)
        .range(0.0..=100.0)
        .suffix("%")
        .width(FIELD_WIDTH);
    let answer = deed::leading(row, &["key.set_easing"], |row| {
        NumberField::new(spec, value, context.config).show(row, availability)
    });
    if answer.response.drag_started() {
        actions.push(EditorAction::BeginGesture.into());
    }
    if let NumberEdit::Changed(entered) = answer.edit {
        let edits = reach_edits(&chosen, side, entered / 100.0, clip.id());
        // Пока число ведут рукой, это кадры одного движения, а набранное с клавиатуры — сразу правка.
        actions.push(EditorAction::Preview(EditorCommand::Group(edits)).into());
    }
    if answer.response.drag_stopped() {
        actions.push(EditorAction::CommitGesture.into());
    }
}

/// Выбранный ключ: чего он, на каком графике, какой по счёту и какую долю отрезка занимает его плавность.
type Reached = (KeyframeParameter, Graph, usize, f64);

/// Ставит плавности всех выбранных ключей с этой стороны одну и ту же долю отрезка.
fn reach_edits(chosen: &[Reached], side: Whisker, share: f64, clip: ClipId) -> Vec<EditorCommand> {
    let edits = chosen.iter().flat_map(|(parameter, graph, index, _)| {
        let pull = graph.with_reach(*index, side, share);
        let changed = pull.map(|pull: Pull| graph.pulled(*index, side, pull, OtherHandle::Stays));
        changed.into_iter().flatten().map(move |(at, easing)| {
            EditorCommand::SetClipKeyframeEasing {
                clip,
                parameter: *parameter,
                at,
                easing,
            }
        })
    });
    edits.collect()
}

/// Треугольник раскрытия: вниз — дорожки видны, вправо — свёрнуты.
/// Рисуется линиями: в шрифте интерфейса треугольника вниз нет, вместо него выходил квадрат.
pub(in crate::ui::timeline) fn paint_disclosure(
    painter: &egui::Painter,
    center: Pos2,
    expanded: bool,
    color: Color32,
) {
    const HALF: f32 = 4.0;
    let points = if expanded {
        vec![
            center + Vec2::new(-HALF, -HALF * 0.6),
            center + Vec2::new(HALF, -HALF * 0.6),
            center + Vec2::new(0.0, HALF * 0.8),
        ]
    } else {
        vec![
            center + Vec2::new(-HALF * 0.6, -HALF),
            center + Vec2::new(HALF * 0.8, 0.0),
            center + Vec2::new(-HALF * 0.6, HALF),
        ]
    };
    painter.add(egui::Shape::convex_polygon(points, color, Stroke::NONE));
}

/// Добавляет переходы к предыдущему/следующему ключу выбранной дорожки.
pub(super) fn draw_navigation(
    ui: &mut Ui,
    header: Rect,
    clip: &Clip,
    state: &UiState,
    config: &AppConfig,
    actions: &mut Vec<TimelineAction>,
) {
    let button_size = Vec2::new(42.0, header.height());
    let next_rect = Rect::from_min_size(
        header.right_top() - Vec2::new(button_size.x, 0.0),
        button_size,
    );
    let previous_rect = Rect::from_min_size(
        next_rect.left_top() - Vec2::new(button_size.x, 0.0),
        button_size,
    );
    let previous = ui.interact(
        previous_rect,
        ui.make_persistent_id("timeline_keyframe_previous"),
        Sense::click(),
    );
    let next = ui.interact(
        next_rect,
        ui.make_persistent_id("timeline_keyframe_next"),
        Sense::click(),
    );
    ui.painter().text(
        previous_rect.center(),
        Align2::CENTER_CENTER,
        "◀",
        FontId::proportional(11.0),
        config.theme.text_primary,
    );
    ui.painter().text(
        next_rect.center(),
        Align2::CENTER_CENTER,
        "▶",
        FontId::proportional(11.0),
        config.theme.text_primary,
    );
    let local = clip.local_time(state.player.playhead());
    let seek = |key: ShownKey| {
        TimelineAction::Transport(TransportAction::Seek(clip.key_on_timeline(key.at)))
    };
    for (step, label) in [(&previous, "Previous keyframe"), (&next, "Next keyframe")] {
        step.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
    }
    if previous
        .leads_to(&["player.seek"])
        .on_hover_text("Previous keyframe")
        .clicked()
    {
        actions.extend(neighbouring_key(clip, state, local, Neighbour::Previous).map(seek));
    }
    if next
        .leads_to(&["player.seek"])
        .on_hover_text("Next keyframe")
        .clicked()
    {
        actions.extend(neighbouring_key(clip, state, local, Neighbour::Next).map(seek));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Neighbour {
    Previous,
    Next,
}

/// Ищет соседа в выбранной дорожке, а без выбранного ключа — среди всех ручек клипа.
fn neighbouring_key(
    clip: &Clip,
    state: &UiState,
    local: Time,
    side: Neighbour,
) -> Option<ShownKey> {
    let selected = state
        .timeline
        .keys
        .last_selected()
        .filter(|selection| selection.clip == clip.id())
        .map(|selection| selection.parameter)
        .filter(|parameter| clip.keyframe_track(*parameter).is_some());
    let parameters = selected.map_or_else(|| clip.animated_parameters(), |one| vec![one]);
    let tracks = parameters
        .into_iter()
        .filter_map(|parameter| clip.keyframe_track(parameter));
    match side {
        Neighbour::Previous => tracks
            .filter_map(|track| track.previous(local))
            .max_by_key(|key| key.at),
        Neighbour::Next => tracks
            .filter_map(|track| track.next(local))
            .min_by_key(|key| key.at),
    }
}

#[cfg(test)]
mod tests {
    use super::{Neighbour, neighbouring_key};
    use crate::model::fixtures::FixtureId;
    use crate::model::keyframe::StyleParameter;
    use crate::model::media::MediaKind;
    use crate::model::time::Time;
    use crate::state::UiState;
    use crate::state::key_desk::KeyframeSelection;
    use crate::test_support::DirectEdits;
    use crate::test_support::fixture_project;

    fn seconds(value: f64) -> Time {
        Time::try_from_secs_f64(value).expect("valid test time")
    }

    // Previous/next следуют выбранной дорожке, а не незаметно перескакивают на другой параметр.
    #[test]
    fn selected_lane_navigates_between_its_own_neighbours() {
        let mut project = fixture_project(FixtureId::Demo);
        let clip = project
            .tracks()
            .iter()
            .flat_map(|track| track.clips())
            .find(|clip| clip.stream() == MediaKind::Video)
            .expect("fixture has a video clip")
            .id();
        project
            .set_clip_keyframe(clip, StyleParameter::PositionX.into(), seconds(1.0), 10.0)
            .unwrap();
        project
            .set_clip_keyframe(clip, StyleParameter::PositionX.into(), seconds(2.0), 20.0)
            .unwrap();
        project
            .set_clip_keyframe(clip, StyleParameter::Opacity.into(), seconds(1.5), 50.0)
            .unwrap();
        let clip = project.clip(clip).expect("clip remains");
        let mut state = UiState::default();
        state.select_clip(clip.id());
        state.choose_keys(vec![KeyframeSelection {
            clip: clip.id(),
            parameter: StyleParameter::PositionX.into(),
            at: seconds(1.0),
        }]);

        assert_eq!(
            neighbouring_key(clip, &state, seconds(1.0), Neighbour::Next).map(|key| key.at),
            Some(seconds(2.0))
        );
        assert_eq!(
            neighbouring_key(clip, &state, seconds(2.0), Neighbour::Previous).map(|key| key.at),
            Some(seconds(1.0))
        );
    }
}
