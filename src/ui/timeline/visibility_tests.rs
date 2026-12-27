//! Приёмка отрисовки перекрывающихся интервалов после прокрутки.

use super::*;
use crate::test_support::DirectEdits;

// Концы клипов оверлея не упорядочены: длинный клип остаётся видимым после прокрутки.
#[test]
fn long_overlapping_clip_renders_after_scrolling_past_short_neighbours() {
    let config = AppConfig::default();
    let mut project = Project::new(ProjectSettings::default());
    let overlay = project.add_track(TrackKind::Video, "Overlay");
    project.add_track(TrackKind::Video, "Main");
    let source = project
        .add_media_source("long.mp4", MediaKind::Video, secs(100.0))
        .unwrap();
    for (start, end) in [(0.0, 100.0), (1.0, 2.0), (3.0, 4.0)] {
        project
            .add_clip(
                overlay,
                ClipSpec::media(
                    "clip",
                    source,
                    TimeRange::new(secs(start), secs(end)).unwrap(),
                    Time::ZERO,
                    Speed::NORMAL,
                ),
            )
            .unwrap();
    }
    let mut state = UiState::default();
    prepare(
        &mut state,
        &project,
        TimelineZoom::manual(100.0),
        PANEL_SIZE,
        &config,
    );
    let width = clips_width(PANEL_SIZE, &config);
    state.timeline.scroll_to(
        secs(10.0),
        TimeSpan::of_project(project.content_duration()),
        width,
    );
    let shapes = paint(
        &mut state,
        &project,
        PANEL_SIZE,
        &config,
        vec![(Vec::new(), 0.0)],
    );
    assert!(
        !clip_rects(&shapes, &config).is_empty(),
        "visible long overlay clip disappeared"
    );
    // Начинка клипа, который начался за краем панели, — те его секунды, что на экране.
    let requested = REQUESTED_FRAMES.take();
    let shown = 10.0..10.0 + f64::from(width) / 100.0;
    assert!(requested.len() > 3, "{requested:?}");
    // Плитка крупнее шага сетки, поэтому крайняя может начаться чуть раньше окна.
    assert!(
        requested
            .iter()
            .map(|at| at.as_secs_f64())
            .all(|at| (shown.start - 2.0..shown.end).contains(&at)),
        "{shown:?}: {requested:?}"
    );
}
