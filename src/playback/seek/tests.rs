//! Recording presentation доказывает доставку frame payload; GPU proof — S29.
use super::*;
use crate::model::{
    error::ModelError,
    media::{MediaKind, MediaSourceSpec, MediaStreams},
    project::{ClipSpec, Project, Speed, TrackKind},
    rational::Rational,
    settings::ProjectSettings,
    time::{TICKS_PER_SECOND, Time, TimeRange},
};
use crate::playback::{plan::PlaybackPlan, time::EngineTimebase};
use media_core::{TimeBase, TrackId, TrackTimestamp, TrackTimestampUnits};

fn project_at(ticks: i64) -> ProjectTime {
    ProjectTime::new(Time::from_ticks(ticks))
}
fn source_at(ticks: i64) -> SourceTime {
    SourceTime::new(Time::from_ticks(ticks))
}

fn fixture() -> (Project, PlaybackPlan, ClipId) {
    fixture_with_mapping(
        2 * TICKS_PER_SECOND,
        100 * (TICKS_PER_SECOND * 1001 / 30000),
        Speed::from_ratio(Rational::new(3, 2).unwrap()).unwrap(),
    )
}

fn fixture_with_mapping(start: i64, trim: i64, speed: Speed) -> (Project, PlaybackPlan, ClipId) {
    let mut project = Project::new(ProjectSettings::default());
    let source = project
        .add_source(MediaSourceSpec::new(
            "fractional",
            MediaStreams {
                video: true,
                audio: false,
            },
            Time::from_ticks(40 * TICKS_PER_SECOND),
        ))
        .unwrap();
    let track = project.add_track(TrackKind::Video, "video");
    let clip = project
        .add_clip(
            track,
            ClipSpec::media_stream(
                "trimmed",
                source,
                MediaKind::Video,
                TimeRange::new(
                    Time::from_ticks(start),
                    Time::from_ticks(start + 3 * TICKS_PER_SECOND),
                )
                .unwrap(),
                Time::from_ticks(trim),
                speed,
            ),
        )
        .unwrap();
    let plan = PlaybackPlan::snapshot(&project).unwrap();
    (project, plan, clip)
}

fn clip(plan: &PlaybackPlan) -> &PlaybackClip {
    &plan.visual().tracks()[0].clips()[0]
}

fn engine_pts(units: i64) -> FrameTimestamp {
    FrameTimestamp::from_engine(Some(TrackTimestamp::new(
        TrackId::new(0),
        units,
        TimeBase::new(1001, 30000).unwrap(),
    )))
    .unwrap()
}

fn coverage(start: FrameTimestamp, end: FrameTimestamp) -> FrameCoverage {
    let (FrameTimestamp::Known(start), FrameTimestamp::Known(end)) = (start, end) else {
        panic!("test coverage requires known PTS")
    };
    FrameCoverage::new(start, end).unwrap()
}

#[derive(Default)]
struct RecordingPresentation {
    shown: Vec<AcceptedFrame<u8>>,
}
impl RecordingPresentation {
    fn deliver(&mut self, result: FrameAcceptance<u8>) {
        if let FrameAcceptance::Ready(frame) = result {
            self.shown.push(frame);
        }
    }
}

#[test]
fn fractional_seek_between_frames_delivers_actual_frame_and_truthful_shown_time() {
    let (project, plan, id) = fixture();
    let before = project.clone();
    let original_plan = plan.clone();
    let frame_duration = TICKS_PER_SECOND * 1001 / 30000;
    let target_time = project_at(2 * TICKS_PER_SECOND + frame_duration * 5 / 3);
    let mut seek = SeekAcceptance::default();
    let target = seek.request(clip(&plan), target_time).unwrap();
    assert_eq!(
        target.source.time(),
        project
            .clip(id)
            .unwrap()
            .source_time_at(target_time.time())
            .unwrap()
    );
    assert_eq!(
        target.source,
        source_at(frame_duration * 102 + frame_duration / 2)
    );
    let mut presenter = RecordingPresentation::default();
    presenter.deliver(seek.accept(
        target.key,
        engine_pts(101),
        Some(coverage(engine_pts(101), engine_pts(102))),
        1,
    ));
    assert!(presenter.shown.is_empty());
    assert_eq!(seek.pending(), Some(target));
    presenter.deliver(seek.accept(
        target.key,
        engine_pts(102),
        Some(coverage(engine_pts(102), engine_pts(103))),
        2,
    ));
    assert!(seek.pending().is_none());
    assert_eq!(presenter.shown.len(), 1);
    let shown = &presenter.shown[0];
    assert_eq!(shown.frame, 2);
    assert_eq!(shown.target.project, target_time);
    assert_eq!(shown.actual_source, source_at(frame_duration * 102));
    assert_eq!(
        shown.shown_project,
        project_at(2 * TICKS_PER_SECOND + frame_duration * 4 / 3)
    );
    assert_ne!(shown.actual_source, target.source);
    assert_ne!(shown.shown_project, target.project);
    assert_eq!(project, before);
    assert_eq!(plan, original_plan);
}

#[test]
fn stale_unknown_and_uncovered_frames_cannot_change_surface_or_complete_new_seek() {
    let (_, plan, _) = fixture();
    let mut seek = SeekAcceptance::default();
    let old = seek
        .request(clip(&plan), project_at(2 * TICKS_PER_SECOND))
        .unwrap();
    let target = seek
        .request(clip(&plan), project_at(2 * TICKS_PER_SECOND + 1))
        .unwrap();
    let accepted_coverage = coverage(engine_pts(100), engine_pts(101));
    let cases = [
        (
            old.key,
            engine_pts(100),
            Some(accepted_coverage),
            IgnoredFrame::Stale,
        ),
        (
            target.key,
            FrameTimestamp::from_engine(None).unwrap(),
            Some(accepted_coverage),
            IgnoredFrame::UnknownPts,
        ),
        (
            target.key,
            engine_pts(100),
            None,
            IgnoredFrame::MissingCoverage,
        ),
        (
            target.key,
            engine_pts(101),
            Some(accepted_coverage),
            IgnoredFrame::InconsistentCoverage,
        ),
        (
            target.key,
            engine_pts(-2),
            Some(coverage(engine_pts(-2), engine_pts(-1))),
            IgnoredFrame::BeforeTarget,
        ),
    ];
    let mut presenter = RecordingPresentation::default();
    for (key, pts, interval, reason) in cases {
        let response = seek.accept(key, pts, interval, 7);
        assert_eq!(response, FrameAcceptance::Ignored { reason, frame: 7 });
        presenter.deliver(response);
        assert!(presenter.shown.is_empty());
        assert_eq!(seek.pending(), Some(target));
    }
    assert_eq!(
        seek.refuse(old.key, SeekRefusal::EndOfStream),
        RefusalOutcome::Stale
    );
    assert_eq!(seek.pending(), Some(target));
    presenter.deliver(seek.accept(target.key, engine_pts(100), Some(accepted_coverage), 8));
    assert_eq!(presenter.shown[0].frame, 8);
    presenter.deliver(seek.accept(old.key, engine_pts(100), Some(accepted_coverage), 9));
    assert_eq!(presenter.shown.len(), 1);
}

#[test]
fn exact_coverage_end_and_clip_end_are_exclusive() {
    let (_, plan, _) = fixture();
    let mut seek = SeekAcceptance::default();
    let mapping = clip(&plan).time_mapping();
    let FrameTimestamp::Known(source_target) = engine_pts(103) else {
        unreachable!()
    };
    let target = seek
        .request(clip(&plan), mapping.project_at(source_target).unwrap())
        .unwrap();
    assert_eq!(target.source, source_target);
    assert_eq!(
        seek.accept(
            target.key,
            engine_pts(102),
            Some(coverage(engine_pts(102), engine_pts(103))),
            2
        ),
        FrameAcceptance::Ignored {
            reason: IgnoredFrame::BeforeTarget,
            frame: 2
        }
    );
    let end = ProjectTime::new(clip(&plan).timeline().end());
    assert_eq!(seek.request(clip(&plan), end), Err(SeekError::OutsideClip));
    assert_eq!(seek.pending(), Some(target));
    assert_eq!(
        seek.request(clip(&plan), project_at(-1)),
        Err(SeekError::OutsideClip)
    );
    assert_eq!(seek.pending(), Some(target));
    assert!(matches!(
        seek.accept(
            target.key,
            engine_pts(103),
            Some(coverage(engine_pts(103), engine_pts(104))),
            3
        ),
        FrameAcceptance::Ready(_)
    ));
    let last = project_at(end.time().ticks() - 1);
    assert!(seek.request(clip(&plan), last).is_ok());
}

#[test]
fn absent_resource_and_each_terminal_refusal_clear_only_matching_pending_request() {
    let (_, plan, _) = fixture();
    let mut seek = SeekAcceptance::default();
    let target = seek
        .request(clip(&plan), project_at(2 * TICKS_PER_SECOND))
        .unwrap();
    for reason in [
        SeekRefusal::SourceUnavailable,
        SeekRefusal::EndOfStream,
        SeekRefusal::Cancelled,
        SeekRefusal::Failed("decoder failure".into()),
    ] {
        let target = seek.request(clip(&plan), target.project).unwrap();
        assert_eq!(
            seek.refuse(target.key, reason.clone()),
            RefusalOutcome::Cleared { target, reason }
        );
        assert!(seek.pending().is_none());
        assert_eq!(
            seek.accept(target.key, FrameTimestamp::Unknown, None, 4),
            FrameAcceptance::Ignored {
                reason: IgnoredFrame::NoPendingSeek,
                frame: 4
            }
        );
        assert_eq!(
            seek.refuse(target.key, SeekRefusal::Cancelled),
            RefusalOutcome::NoPending
        );
    }
    assert!(
        PlaybackPlan::snapshot(&Project::new(ProjectSettings::default()))
            .unwrap()
            .active_visual_at(Time::ZERO)
            .next()
            .is_none()
    );
}

#[test]
fn signed_engine_units_invalid_bases_and_overflow_are_observable() {
    let base = EngineTimebase::new(TimeBase::new(1001, 30000).unwrap()).unwrap();
    for units in [-100, -1, 0, 1, 100] {
        let source = base.source_time(TrackTimestampUnits::new(units)).unwrap();
        assert_eq!(
            source.time().ticks(),
            units * (TICKS_PER_SECOND * 1001 / 30000)
        );
        assert_eq!(base.source_units(source).unwrap().get(), units);
    }
    for invalid in [
        TimeBase { numer: 0, denom: 1 },
        TimeBase { numer: 1, denom: 0 },
    ] {
        assert!(matches!(
            EngineTimebase::new(invalid),
            Err(TimeError::InvalidTimeBase)
        ));
    }
    assert_eq!(
        base.source_time(TrackTimestampUnits::new(i64::MAX)),
        Err(TimeError::Arithmetic(ModelError::TimeOutOfRange))
    );
    let tiny = EngineTimebase::new(TimeBase {
        numer: 1,
        denom: u32::MAX,
    })
    .unwrap();
    assert_eq!(
        tiny.source_time(TrackTimestampUnits::new(-1)).unwrap(),
        source_at(-1)
    );
    assert_eq!(
        tiny.source_units(source_at(i64::MAX)),
        Err(TimeError::Arithmetic(ModelError::TimeOutOfRange))
    );
    assert_eq!(
        FrameCoverage::new(source_at(1), source_at(1)),
        Err(TimeError::InvalidCoverage)
    );
    assert_eq!(
        FrameCoverage::new(source_at(2), source_at(1)),
        Err(TimeError::InvalidCoverage)
    );
}

#[test]
fn mapping_preserves_model_rounding_signed_preroll_and_checked_extremes() {
    let map = ClipTimeMapping::new(
        TimeRange::new(Time::from_ticks(10), Time::from_ticks(20)).unwrap(),
        source_at(0),
        Speed::from_ratio(Rational::new(1, 3).unwrap()).unwrap(),
    );
    assert_eq!(map.source_at(project_at(11)).unwrap(), source_at(1));
    assert_eq!(map.source_at(project_at(9)).unwrap(), source_at(-1));
    assert_eq!(map.project_at(source_at(-1)).unwrap(), project_at(7));
    let huge = Rational::whole(u64::MAX);
    for ticks in [i64::MAX, i64::MIN] {
        assert_eq!(
            Time::from_ticks(ticks).multiplied(huge),
            Err(ModelError::TimeOutOfRange)
        );
        let tiny = Rational::new(1, u64::MAX).unwrap();
        assert_eq!(
            Time::from_ticks(ticks).divided(tiny),
            Err(ModelError::TimeOutOfRange)
        );
    }
    // Огромный промежуточный продукт с представимым результатом также не паникует.
    assert_eq!(
        Time::from_ticks(i64::MIN)
            .multiplied(Rational::new(u64::MAX - 1, u64::MAX).unwrap())
            .unwrap(),
        Time::from_ticks(i64::MIN + 1)
    );
    let near_end = ClipTimeMapping::new(
        TimeRange::new(Time::from_ticks(i64::MAX - 10), Time::from_ticks(i64::MAX)).unwrap(),
        source_at(0),
        Speed::NORMAL,
    );
    assert_eq!(
        near_end.source_at(project_at(i64::MAX - 1)).unwrap(),
        source_at(9)
    );
    assert_eq!(
        near_end.project_at(source_at(11)),
        Err(ModelError::TimeOutOfRange)
    );
}

#[test]
fn negative_pts_crossing_target_is_truthful_but_projection_failure_is_terminal() {
    let (_, plan, _) = fixture_with_mapping(0, 0, Speed::NORMAL);
    let mut seek = SeekAcceptance::default();
    let target = seek.request(clip(&plan), project_at(0)).unwrap();
    let signed = source_at(-1);
    let mut presenter = RecordingPresentation::default();
    presenter.deliver(
        seek.accept(
            target.key,
            FrameTimestamp::Known(signed),
            Some(
                FrameCoverage::new(
                    signed,
                    SourceTime::new(
                        target
                            .source
                            .time()
                            .checked_add(Time::from_ticks(1))
                            .unwrap(),
                    ),
                )
                .unwrap(),
            ),
            42,
        ),
    );
    assert_eq!(presenter.shown[0].actual_source, signed);
    assert!(presenter.shown[0].shown_project.time().is_negative());
    assert!(seek.pending().is_none());
    let (_, plan, _) = fixture();
    let target = seek
        .request(clip(&plan), project_at(2 * TICKS_PER_SECOND))
        .unwrap();
    let impossible = source_at(i64::MIN);
    let result = seek.accept(
        target.key,
        FrameTimestamp::Known(impossible),
        Some(FrameCoverage::new(impossible, source_at(i64::MAX)).unwrap()),
        43,
    );
    assert_eq!(
        result,
        FrameAcceptance::Failed {
            target,
            error: TimeError::Arithmetic(ModelError::TimeOutOfRange),
            frame: 43
        }
    );
    presenter.deliver(result);
    assert_eq!(presenter.shown.len(), 1);
    assert!(seek.pending().is_none());
}

#[test]
fn generation_errors_preserve_existing_pending_and_return_payload_ownership() {
    let (_, plan, _) = fixture();
    let mut seek = SeekAcceptance::default();
    let target = seek
        .request(clip(&plan), project_at(2 * TICKS_PER_SECOND))
        .unwrap();
    seek.generation = u64::MAX;
    assert_eq!(
        seek.request(clip(&plan), target.project),
        Err(SeekError::GenerationExhausted)
    );
    assert_eq!(seek.pending(), Some(target));
    struct Payload(std::rc::Rc<std::cell::Cell<u32>>);
    impl Drop for Payload {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1);
        }
    }
    let releases = std::rc::Rc::new(std::cell::Cell::new(0));
    let result = seek.accept(
        target.key,
        FrameTimestamp::Unknown,
        None,
        Payload(releases.clone()),
    );
    assert_eq!(releases.get(), 0);
    drop(result);
    assert_eq!(releases.get(), 1);
    assert_eq!(seek.pending(), Some(target));
}

#[test]
fn audio_ack_cannot_complete_video_seek_or_change_an_absent_pending() {
    let (_, plan, _) = fixture();
    let mut seek = SeekAcceptance::default();
    assert_eq!(
        seek.acknowledge_audio(SeekKey {
            clip: clip(&plan).id(),
            generation: 1
        }),
        AudioAckOutcome::NoPending
    );
    let old = seek
        .request(clip(&plan), project_at(2 * TICKS_PER_SECOND))
        .unwrap();
    let target = seek
        .request(clip(&plan), project_at(2 * TICKS_PER_SECOND))
        .unwrap();
    assert_eq!(seek.acknowledge_audio(old.key), AudioAckOutcome::Stale);
    assert_eq!(
        seek.acknowledge_audio(target.key),
        AudioAckOutcome::NotAudioGate
    );
    assert_eq!(seek.pending(), Some(target));
    assert!(matches!(
        seek.refuse(target.key, SeekRefusal::Cancelled),
        RefusalOutcome::Cleared { .. }
    ));
    assert_eq!(
        seek.acknowledge_audio(target.key),
        AudioAckOutcome::NoPending
    );
    assert_eq!(seek.pending(), None);
}

/// Seek в точку до первого PTS источника: первый кадр потока начинается после цели
/// и обязан завершить seek, иначе pending висит вечно (кадров раньше не будет).
#[test]
fn target_before_first_source_pts_settles_on_first_frame_after_target() {
    let (_, plan, _) = fixture();
    let mut seek = SeekAcceptance::default();
    let target = seek
        .request(clip(&plan), project_at(2 * TICKS_PER_SECOND))
        .unwrap();
    // Первый кадр источника начинается строго после цели (target.source = 100 кадров).
    let first = engine_pts(105);
    assert!(coverage(first, engine_pts(106)).start() > target.source);
    let accepted = seek.accept(target.key, first, Some(coverage(first, engine_pts(106))), 5);
    let FrameAcceptance::Ready(accepted) = accepted else {
        panic!("кадр после цели должен завершить seek: {accepted:?}");
    };
    assert_eq!(accepted.target, target);
    assert_eq!(accepted.frame, 5);
    assert!(accepted.actual_source > target.source);
    assert!(seek.pending().is_none());
}

/// Preroll-кадры раньше цели игнорируются, а кадр после разрыва всё равно завершает seek.
#[test]
fn frame_after_target_settles_even_after_ignored_preroll_frames() {
    let (_, plan, _) = fixture();
    let mut seek = SeekAcceptance::default();
    let target = seek
        .request(clip(&plan), project_at(2 * TICKS_PER_SECOND + 10))
        .unwrap();
    let early = seek.accept(
        target.key,
        engine_pts(98),
        Some(coverage(engine_pts(98), engine_pts(99))),
        1,
    );
    assert!(matches!(
        early,
        FrameAcceptance::Ignored {
            reason: IgnoredFrame::BeforeTarget,
            ..
        }
    ));
    assert_eq!(seek.pending(), Some(target));
    assert!(matches!(
        seek.accept(
            target.key,
            engine_pts(103),
            Some(coverage(engine_pts(103), engine_pts(104))),
            2
        ),
        FrameAcceptance::Ready(_)
    ));
}

/// Сгенерированный текст подтверждает seek кадром worker-а (как video), а не audio-ack:
/// выбор gate явный для каждого вида stream.
#[test]
fn generated_text_seek_completes_by_a_frame_and_not_by_audio_ack() {
    let mut project = Project::new(ProjectSettings::default());
    let track = project.add_track(TrackKind::Text, "text");
    project
        .add_clip(
            track,
            ClipSpec::text(
                "Title",
                "One",
                TimeRange::new(Time::ZERO, Time::from_ticks(3 * TICKS_PER_SECOND)).unwrap(),
            ),
        )
        .unwrap();
    let plan = PlaybackPlan::snapshot(&project).unwrap();
    let text_clip = plan
        .visual()
        .tracks()
        .iter()
        .flat_map(|track| track.clips())
        .next()
        .unwrap();
    let mut seek = SeekAcceptance::default();
    let target = seek.request(text_clip, project_at(1)).unwrap();
    assert_eq!(seek.pending(), Some(target));
    assert_eq!(
        seek.acknowledge_audio(target.key),
        AudioAckOutcome::NotAudioGate
    );
    let first = SourceTime::new(Time::ZERO);
    let accepted = seek.accept(
        target.key,
        FrameTimestamp::Known(first),
        Some(FrameCoverage::new(first, source_at(2)).unwrap()),
        1,
    );
    assert!(matches!(accepted, FrameAcceptance::Ready(_)));
    assert_eq!(seek.pending(), None);
}

/// Контракт S3: кадр, чей coverage.start() не равен его PTS, не принимается —
/// owner coverage обязан строить его из того же timestamp, что и PTS.
#[test]
fn coverage_start_must_equal_frame_pts_exactly() {
    let (_, plan, _) = fixture();
    let mut seek = SeekAcceptance::default();
    let target = seek
        .request(clip(&plan), project_at(2 * TICKS_PER_SECOND))
        .unwrap();
    let pts = engine_pts(100);
    let FrameTimestamp::Known(pts_time) = pts else {
        unreachable!()
    };
    let shifted_start = SourceTime::new(pts_time.time().checked_add(Time::from_ticks(1)).unwrap());
    let skewed = FrameCoverage::new(shifted_start, engine_end(101)).unwrap();
    assert!(matches!(
        seek.accept(target.key, pts, Some(skewed), 1),
        FrameAcceptance::Ignored {
            reason: IgnoredFrame::InconsistentCoverage,
            ..
        }
    ));
    assert_eq!(seek.pending(), Some(target));
}

fn engine_end(units: i64) -> SourceTime {
    let FrameTimestamp::Known(time) = engine_pts(units) else {
        unreachable!()
    };
    time
}
