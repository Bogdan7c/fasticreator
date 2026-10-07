//! Отложенные transport-интенты, пока старый owner ещё физически освобождается.
use super::*;
use crate::app::playback_invalidation_tests::{at, command, playing, settle};
use crate::editor::EditorCommand;

/// Монтажная правка переводит старый runtime в retiring: нового active ещё нет.
/// Возвращает app именно в этом состоянии, без sync, который мог бы завершить cleanup.
fn app_with_retiring_owner() -> (crate::app::EditorApp, egui::Context) {
    let (mut app, context, clip) = playing();
    app.playback.simulation().queue_late_frame_on_release();
    command(&mut app, EditorCommand::SplitClip { clip, at: at(2.0) });
    assert_eq!(app.playback.retiring_count(), 1);
    assert!(app.playback.active.is_none());
    (app, context)
}

/// Два интента подряд не должны перезаписывать друг друга: Seek, затем Play.
#[test]
fn consecutive_intents_while_retiring_replay_in_order() {
    let (mut app, context) = app_with_retiring_owner();
    app.playback
        .transport(TransportAction::Seek(at(0.5)), &mut app.state.player);
    app.playback
        .transport(TransportAction::TogglePlayback, &mut app.state.player);
    settle(&context, &mut app, 0.3);
    assert_eq!(app.playback.retiring_count(), 0);
    assert!(
        app.state.player.is_playing(),
        "Play issued after Seek must not be lost"
    );
    assert!(
        app.state.player.playhead() < at(1.0),
        "Seek issued before Play must not be overwritten: {:?}",
        app.state.player.playhead()
    );
}

/// View-фаза scrub применяется один раз; replay не повторяет `apply_view_action`:
/// Begin и End отложены вместе, и итог — завершённый scrub, не зависший Seeking.
#[test]
fn deferred_scrub_replay_does_not_reapply_view_phase() {
    let (mut app, context) = app_with_retiring_owner();
    app.playback.transport(
        TransportAction::BeginScrub {
            at: at(0.5),
            pause_playback: true,
        },
        &mut app.state.player,
    );
    app.playback
        .transport(TransportAction::EndScrub(at(0.5)), &mut app.state.player);
    settle(&context, &mut app, 0.3);
    assert_eq!(app.playback.retiring_count(), 0);
    assert_ne!(
        app.state.player.preview_status(),
        PreviewStatus::Seeking,
        "scrub ended before replay; replayed BeginScrub would leave Seeking"
    );
    assert_eq!(app.state.player.playhead(), at(0.5));
}

/// Очередь ограничена: переполнение — видимая ошибка, а не рост памяти и не тихая потеря.
#[test]
fn deferred_queue_is_bounded_and_overflow_is_reported() {
    let (mut app, _context) = app_with_retiring_owner();
    for _ in 0..=MAX_DEFERRED_TRANSPORT_INTENTS {
        app.playback
            .transport(TransportAction::StepFrames(1), &mut app.state.player);
    }
    assert!(
        app.playback
            .errors
            .iter()
            .any(|error| error.contains("deferred transport queue is full")),
        "overflow must be reported: {:?}",
        app.playback.errors
    );
}
