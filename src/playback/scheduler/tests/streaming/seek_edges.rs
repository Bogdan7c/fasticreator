//! Краевые случаи seek в streaming: late/future первый кадр, source EOF, частичная ошибка.
use super::*;

fn event(producer: &Producer, body: EventBody<u64>) -> PollEvent<u64> {
    PollEvent::Event(PlaybackEvent {
        identity: StreamIdentity {
            source: producer.source,
            seek: producer.epoch,
        },
        body,
    })
}

/// Playing seek: опоздавший первый кадр не завершает seek и не выдаёт старый
/// pre-seek кадр за удовлетворивший новую цель; презентуется только реально подходящий.
#[test]
fn late_first_frame_after_playing_seek_keeps_seek_pending_instead_of_retaining_old_frame() {
    let (mut root, time, mut producer, mut audio, mut recording) = running();
    producer.frame(1, 3., 3.1);
    root.turn(&mut audio, &mut recording).unwrap();
    assert_eq!(recording.frames.len(), 1);

    root.seek(ProjectTime::new(secs(0.2)), &mut audio).unwrap();
    root.turn(&mut audio, &mut recording).unwrap();
    producer.latest_seek();
    // Часы убежали вперёд: цель seek (3.2) и её coverage уже в прошлом.
    time.0.store(500, Ordering::Relaxed);
    producer.frame(2, 3.2, 3.3);
    let turn = root.turn(&mut audio, &mut recording).unwrap();
    assert!(
        matches!(turn.surfaces[0].1, SurfaceState::PendingSeek(_)),
        "старый кадр не должен считаться ответом на новый seek"
    );
    assert!(matches!(turn.seeks[0].1, SeekState::Pending(_)));
    assert!(turn.presentation.iter().any(|event| matches!(
        event,
        PresentationEvent::Dropped {
            reason: DropReason::Late,
            ..
        }
    )));
    assert_eq!(recording.frames.len(), 1);

    // Кадр, покрывающий текущее время (3.7), завершает seek и показывается.
    producer.frame(3, 3.6, 3.8);
    let turn = root.turn(&mut audio, &mut recording).unwrap();
    assert!(
        matches!(turn.surfaces[0].1, SurfaceState::Retained(m) if m.actual_source == SourceTime::new(secs(3.6)))
    );
    assert_eq!(recording.frames.last().unwrap().1, 3);
    clean(&turn.presentation);
}

/// Future-only первый кадр ждёт своего deadline, seek остаётся pending до показа.
#[test]
fn future_first_frame_after_playing_seek_settles_only_when_it_is_shown() {
    let (mut root, time, mut producer, mut audio, mut recording) = running();
    producer.frame(1, 3., 3.1);
    root.turn(&mut audio, &mut recording).unwrap();
    root.seek(ProjectTime::new(secs(0.2)), &mut audio).unwrap();
    root.turn(&mut audio, &mut recording).unwrap();
    producer.latest_seek();
    producer.frame(2, 3.5, 3.6);
    let turn = root.turn(&mut audio, &mut recording).unwrap();
    assert!(matches!(turn.surfaces[0].1, SurfaceState::PendingSeek(_)));
    assert_eq!(recording.frames.len(), 1);
    time.0.store(300, Ordering::Relaxed);
    let turn = root.turn(&mut audio, &mut recording).unwrap();
    assert!(matches!(turn.surfaces[0].1, SurfaceState::Retained(_)));
    assert_eq!(recording.frames.last().unwrap().1, 2);
}

/// Seek в точку до первого PTS источника: первый кадр потока после цели завершает
/// paused seek и показывается (раньше он игнорировался как AfterTarget навсегда).
#[test]
fn paused_seek_before_first_source_pts_is_settled_by_first_frame() {
    let (mut root, _, mut producer, mut audio, mut recording) = running();
    root.pause(&mut audio).unwrap();
    root.seek(ProjectTime::new(secs(0.2)), &mut audio).unwrap();
    root.turn(&mut audio, &mut recording).unwrap();
    producer.latest_seek();
    producer.frame(5, 3.5, 3.6); // Источник начинается позже цели 3.2.
    let turn = root.turn(&mut audio, &mut recording).unwrap();
    assert!(matches!(turn.surfaces[0].1, SurfaceState::Retained(_)));
    assert!(matches!(turn.seeks[0].1, SeekState::Settled));
    assert_eq!(recording.frames.last().unwrap().1, 5);
}

/// SourceEof снимает pending seek, но не считается сбоем: нет SeekFailed, поверхность
/// не Failed (позднее новый seek не наследует failed-состояние).
#[test]
fn source_eof_clears_pending_seek_without_marking_it_failed() {
    let (mut root, _, mut producer, mut audio, mut recording) = running();
    root.pause(&mut audio).unwrap();
    root.seek(ProjectTime::new(secs(0.2)), &mut audio).unwrap();
    root.turn(&mut audio, &mut recording).unwrap();
    producer.latest_seek();
    let eof = event(&producer, EventBody::Terminal(StreamTerminal::SourceEof));
    producer.control.borrow_mut().events.push_back(eof);
    let turn = root.turn(&mut audio, &mut recording).unwrap();
    assert!(!matches!(turn.surfaces[0].1, SurfaceState::Failed));
    assert!(matches!(turn.seeks[0].1, SeekState::Settled));
    assert!(
        !turn
            .presentation
            .iter()
            .any(|event| matches!(event, PresentationEvent::SeekFailed { .. }))
    );
}

/// Failed terminal по-прежнему завершает seek ошибкой, а terminal чужой session
/// (RejectedWorker на уровне adapter) не трогает pending.
#[test]
fn failed_terminal_fails_seek_but_foreign_worker_terminal_does_not_touch_it() {
    let (mut root, _, mut producer, mut audio, mut recording) = running();
    root.pause(&mut audio).unwrap();
    root.seek(ProjectTime::new(secs(0.2)), &mut audio).unwrap();
    root.turn(&mut audio, &mut recording).unwrap();
    producer.latest_seek();
    let mut sessions = IdentitySequence::<WorkerSession>::default();
    let _first = sessions.issue().unwrap();
    let foreign = sessions.issue().unwrap();
    assert_ne!(foreign, producer.source.session);
    producer
        .control
        .borrow_mut()
        .events
        .push_back(PollEvent::Worker(WorkerEvent {
            plan: producer.source.plan,
            session: foreign,
            body: WorkerEventBody::Terminal(StreamTerminal::SourceEof),
        }));
    let turn = root.turn(&mut audio, &mut recording).unwrap();
    assert!(matches!(turn.surfaces[0].1, SurfaceState::PendingSeek(_)));
    let failed = event(
        &producer,
        EventBody::Terminal(StreamTerminal::Failed(player_core::PlayerError::new(
            player_core::PlayerErrorKind::RuntimeError,
            "worker died",
        ))),
    );
    producer.control.borrow_mut().events.push_back(failed);
    let turn = root.turn(&mut audio, &mut recording).unwrap();
    assert!(matches!(turn.surfaces[0].1, SurfaceState::Failed));
}

/// Ошибка seek одного clip не оставляет остальные без pending seek: часы уже сдвинуты.
#[test]
fn seek_error_on_one_clip_still_requests_remaining_clips_and_reports_error() {
    let (project, first, second) = project();
    let (mut scheduler, _, controls, mut audio) = setup(&project, 4);
    drive(&mut scheduler, &mut audio);
    let _ = controls;
    let mut root = Playback::new(scheduler, NonZeroUsize::new(4).unwrap());
    let mut recording = Recording::default();
    root.turn(&mut audio, &mut recording).unwrap();
    // 1.5с: первый (0..2) и второй (1..3) клипы активны одновременно.
    root.pause(&mut audio).unwrap();
    root.exhaust_seek_generation_for_tests(first);
    let snapshot = root.seek(ProjectTime::new(secs(1.5)), &mut audio).unwrap();
    assert_eq!(snapshot.position, ProjectTime::new(secs(1.5)));
    let turn = root.turn(&mut audio, &mut recording).unwrap();
    assert!(turn.presentation.iter().any(|event| matches!(
        event,
        PresentationEvent::Error(StreamingError::Seek(
            crate::playback::seek::SeekError::GenerationExhausted
        ))
    )));
    let state_of = |clip| {
        turn.seeks
            .iter()
            .find(|(id, _)| *id == clip)
            .map(|(_, s)| *s)
    };
    assert!(matches!(state_of(second), Some(SeekState::Pending(_))));
}
