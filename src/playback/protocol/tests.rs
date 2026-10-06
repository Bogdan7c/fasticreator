//! Проверяем доставку нескольких кадров, а не только промежуточный enqueue.
use super::*;
use super::{fake::*, stream::*};
use crate::playback::time::SourceTime;
use crate::{
    editor::DocumentRevision,
    model::{ids::IdAllocator, time::Time},
};
use player_core::{PlaybackIntent, PlayerErrorKind};
use std::{
    num::{NonZeroU64, NonZeroUsize},
    sync::atomic::{AtomicUsize, Ordering},
};

#[derive(Default)]
struct WakeCounter(AtomicUsize);
impl PlaybackWake for WakeCounter {
    fn wake(&self) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
}
fn identity() -> StreamIdentity {
    StreamIdentity {
        source: SourceIdentity {
            plan: PlanIdentity {
                document: IdentitySequence::<DocumentIdentity>::default()
                    .issue()
                    .unwrap(),
                revision: DocumentRevision::INITIAL,
                generation: IdentitySequence::<PlanGeneration>::default()
                    .issue()
                    .unwrap(),
            },
            session: IdentitySequence::<WorkerSession>::default()
                .issue()
                .unwrap(),
            clip: IdAllocator::default().clip(),
            media: MediaInstanceId::from_non_zero(NonZeroU64::MIN),
        },
        seek: SeekEpoch::Initial,
    }
}
fn command(identity: StreamIdentity) -> CommandEnvelope {
    CommandEnvelope {
        id: IdentitySequence::<CommandId>::default().issue().unwrap(),
        command: PlaybackCommand::Transport {
            source: identity.source,
            action: ExactMediaTransportAction::SetPlaybackIntent {
                intent: PlaybackIntent::StartPlaying,
            },
        },
    }
}
fn frame(identity: StreamIdentity, sequence: FrameSequence, payload: u8) -> PlaybackEvent<u8> {
    PlaybackEvent {
        identity,
        body: EventBody::Frame(StreamFrame {
            sequence,
            timestamp: FrameTimestamp::Known(SourceTime::new(Time::from_ticks(i64::from(payload)))),
            coverage: None,
            payload,
        }),
    }
}
fn publish(fake: &mut ControllableExecutor<u8>, event: PlaybackEvent<u8>) {
    assert!(fake.schedule(event).is_ok());
    fake.publish_scheduled(0).unwrap();
}
/// Consumer получает только принятые кадры; rejected payload остаётся у release owner.
#[derive(Default)]
struct RecordingPresentation {
    shown: Vec<u8>,
    rejected: Vec<u8>,
}
impl RecordingPresentation {
    fn drain(&mut self, fake: &mut ControllableExecutor<u8>, receiver: &mut StreamReceiver) {
        loop {
            match fake.try_next_event() {
                PollEvent::Event(event) => match receiver.accept(event) {
                    EventAcceptance::Accepted(PlaybackEvent {
                        body: EventBody::Frame(frame),
                        ..
                    }) => self.shown.push(frame.payload),
                    EventAcceptance::Rejected {
                        event:
                            PlaybackEvent {
                                body: EventBody::Frame(frame),
                                ..
                            },
                        ..
                    } => self.rejected.push(frame.payload),
                    _ => {}
                },
                PollEvent::Idle => break,
                other => panic!("unexpected {other:?}"),
            }
        }
    }
}
#[test]
fn play_ack_keeps_one_session_stream_open_for_multiple_presented_frames() {
    let identity = identity();
    let wake = Arc::new(WakeCounter::default());
    let mut fake = ControllableExecutor::new(NonZeroUsize::new(4).unwrap(), wake.clone());
    let mut receiver = StreamReceiver::new(identity);
    let mut presentation = RecordingPresentation::default();
    let play = command(identity);
    assert_eq!(fake.try_submit(play), SubmitOutcome::Accepted);
    assert_eq!(fake.try_next_event(), PollEvent::Idle); // задержка owner turn
    assert_eq!(fake.take_command(), Some(play));
    publish(
        &mut fake,
        PlaybackEvent {
            identity,
            body: EventBody::Ack {
                command: play.id,
                outcome: CommandOutcome::Transport(ExactMediaTransportOutcome::Applied {
                    media_instance_id: identity.source.media,
                }),
            },
        },
    );
    let mut sequence = IdentitySequence::<FrameSequence>::default();
    for pixel in [11, 22, 33] {
        publish(&mut fake, frame(identity, sequence.issue().unwrap(), pixel));
    }
    presentation.drain(&mut fake, &mut receiver);
    assert_eq!(presentation.shown, [11, 22, 33]);
    assert!(presentation.rejected.is_empty());
    assert_eq!(receiver.identity(), identity);
    assert!(wake.0.load(Ordering::Relaxed) >= 5);
}
#[test]
fn wrong_document_plan_session_instance_and_seek_cannot_replace_surface() {
    let identity = identity();
    let mut receiver = StreamReceiver::new(identity);
    let mut alternatives = Vec::new();
    let mut wrong = identity;
    let mut documents = IdentitySequence::<DocumentIdentity>::default();
    documents.issue().unwrap();
    wrong.source.plan.document = documents.issue().unwrap();
    alternatives.push(wrong);
    let mut plans = IdentitySequence::<PlanGeneration>::default();
    plans.issue().unwrap();
    wrong = identity;
    wrong.source.plan.generation = plans.issue().unwrap();
    alternatives.push(wrong);
    let mut sessions = IdentitySequence::<WorkerSession>::default();
    sessions.issue().unwrap();
    wrong = identity;
    wrong.source.session = sessions.issue().unwrap();
    alternatives.push(wrong);
    wrong = identity;
    wrong.source.media = MediaInstanceId::from_non_zero(NonZeroU64::new(2).unwrap());
    alternatives.push(wrong);
    let mut ids = IdAllocator::default();
    ids.clip();
    wrong = identity;
    wrong.source.clip = ids.clip();
    alternatives.push(wrong);
    // Получаем настоящий S06 key: никакого обхода приватного поколения.
    let mut project =
        crate::model::project::Project::new(crate::model::settings::ProjectSettings::default());
    let track = project.add_track(crate::model::project::TrackKind::Video, "video");
    let source = project
        .add_source(crate::model::media::MediaSourceSpec::new(
            "source",
            crate::model::media::MediaStreams {
                video: true,
                audio: false,
            },
            Time::from_ticks(100),
        ))
        .unwrap();
    project
        .add_clip(
            track,
            crate::model::project::ClipSpec::media_stream(
                "clip",
                source,
                crate::model::media::MediaKind::Video,
                crate::model::time::TimeRange::new(Time::ZERO, Time::from_ticks(100)).unwrap(),
                Time::ZERO,
                crate::model::project::Speed::NORMAL,
            ),
        )
        .unwrap();
    let plan = crate::playback::plan::PlaybackPlan::snapshot(&project).unwrap();
    let mut seek = crate::playback::seek::SeekAcceptance::default();
    let clip = &plan.visual().tracks()[0].clips()[0];
    let target = seek
        .request(clip, ProjectTime::new(Time::from_ticks(1)))
        .unwrap();
    wrong = identity;
    wrong.seek = SeekEpoch::Seek(target.key);
    alternatives.push(wrong);
    let sequence = IdentitySequence::<FrameSequence>::default()
        .issue()
        .unwrap();
    for wrong in alternatives {
        assert!(matches!(
            receiver.accept(frame(wrong, sequence, 99)),
            EventAcceptance::Rejected {
                reason: RejectReason::WrongIdentity,
                ..
            }
        ));
        assert!(matches!(
            receiver.accept(PlaybackEvent::<u8> {
                identity: wrong,
                body: EventBody::Terminal(StreamTerminal::SourceEof)
            }),
            EventAcceptance::Rejected { .. }
        ));
    }
    assert!(matches!(
        receiver.accept(frame(identity, sequence, 1)),
        EventAcceptance::Accepted(_)
    ));
    assert_eq!(seek.pending(), Some(target)); // протокол не владеет pending seek
    receiver.replace_stream(wrong);
    let newer = seek
        .request(clip, ProjectTime::new(Time::from_ticks(2)))
        .unwrap();
    let mut stale = wrong;
    stale.seek = SeekEpoch::Seek(newer.key);
    assert!(matches!(
        receiver.accept(frame(stale, sequence, 88)),
        EventAcceptance::Rejected {
            reason: RejectReason::WrongIdentity,
            ..
        }
    ));
}
#[test]
fn delayed_reordered_duplicate_frames_are_returned_without_second_presentation() {
    let identity = identity();
    let mut fake = ControllableExecutor::new(
        NonZeroUsize::new(3).unwrap(),
        Arc::new(WakeCounter::default()),
    );
    let mut sequence = IdentitySequence::<FrameSequence>::default();
    let first = frame(identity, sequence.issue().unwrap(), 1);
    let second = frame(identity, sequence.issue().unwrap(), 2);
    assert!(fake.schedule(first).is_ok());
    assert!(fake.schedule(second.clone()).is_ok());
    assert!(fake.schedule(second).is_ok());
    assert_eq!(fake.try_next_event(), PollEvent::Idle);
    fake.publish_scheduled(1).unwrap();
    fake.publish_scheduled(0).unwrap();
    fake.publish_scheduled(0).unwrap();
    let mut presentation = RecordingPresentation::default();
    presentation.drain(&mut fake, &mut StreamReceiver::new(identity));
    assert_eq!(presentation.shown, [2]);
    assert_eq!(presentation.rejected, [1, 2]);
}
#[test]
fn unknown_pts_refusal_and_terminal_have_separate_meanings() {
    let identity = identity();
    let mut receiver = StreamReceiver::new(identity);
    let mut sequence = IdentitySequence::<FrameSequence>::default();
    let mut unknown = frame(identity, sequence.issue().unwrap(), 9);
    if let EventBody::Frame(frame) = &mut unknown.body {
        frame.timestamp = FrameTimestamp::Unknown;
    }
    assert!(matches!(
        receiver.accept(unknown),
        EventAcceptance::Rejected {
            reason: RejectReason::UnknownPts,
            ..
        }
    ));
    assert!(matches!(
        receiver.accept(PlaybackEvent::<u8> {
            identity,
            body: EventBody::SeekRefused(SeekRefusal::EndOfStream)
        }),
        EventAcceptance::Accepted(_)
    ));
    assert!(matches!(
        receiver.accept(frame(identity, sequence.issue().unwrap(), 1)),
        EventAcceptance::Accepted(_)
    ));
    assert!(matches!(
        receiver.accept(PlaybackEvent::<u8> {
            identity,
            body: EventBody::Terminal(StreamTerminal::Failed(failure()))
        }),
        EventAcceptance::Accepted(_)
    ));
    assert!(matches!(
        receiver.accept(frame(identity, sequence.issue().unwrap(), 2)),
        EventAcceptance::Rejected {
            reason: RejectReason::Closed,
            ..
        }
    ));
}
fn failure() -> PlayerError {
    PlayerError::new(PlayerErrorKind::DemuxError, "controlled failure")
}
#[test]
fn admission_capacity_absent_disconnect_fatal_and_noop_stay_distinct() {
    let identity = identity();
    let first = command(identity);
    let mut sequence = IdentitySequence::<CommandId>::default();
    sequence.issue().unwrap();
    let second = CommandEnvelope {
        id: sequence.issue().unwrap(),
        ..first
    };
    let wake = Arc::new(WakeCounter::default());
    let mut fake = ControllableExecutor::<u8>::new(NonZeroUsize::MIN, wake.clone());
    fake.set_availability(FakeAvailability::Absent);
    assert_eq!(fake.try_submit(first), SubmitOutcome::Absent);
    assert_eq!(fake.take_command(), None);
    fake.set_availability(FakeAvailability::Active);
    assert_eq!(fake.try_submit(first), SubmitOutcome::Accepted);
    assert_eq!(fake.try_submit(first), SubmitOutcome::NoOp);
    assert_eq!(fake.try_submit(second), SubmitOutcome::QueueFull(second));
    assert_eq!(fake.take_command(), Some(first));
    assert_eq!(fake.try_submit(second), SubmitOutcome::Accepted);
    fake.set_availability(FakeAvailability::Disconnected);
    assert_eq!(fake.try_submit(first), SubmitOutcome::Disconnected(first));
    fake.set_availability(FakeAvailability::Fatal(failure()));
    assert_eq!(
        fake.try_submit(first),
        SubmitOutcome::Fatal {
            command: first,
            error: failure()
        }
    );
    assert_eq!(fake.take_command(), Some(second)); // ошибки admission не очищают чужую очередь
    assert_eq!(fake.try_next_event(), PollEvent::Fatal(failure()));
    fake.set_availability(FakeAvailability::Disconnected);
    assert_eq!(fake.try_next_event(), PollEvent::Disconnected);
    assert!(wake.0.load(Ordering::Relaxed) > 0);
}
#[test]
fn scheduled_plus_ready_events_share_one_bound_and_preserve_overflow_payload() {
    let identity = identity();
    let mut sequence = IdentitySequence::<FrameSequence>::default();
    let mut fake = ControllableExecutor::new(NonZeroUsize::MIN, Arc::new(WakeCounter::default()));
    let first = frame(identity, sequence.issue().unwrap(), 1);
    assert!(fake.schedule(first).is_ok());
    fake.publish_scheduled(0).unwrap();
    let second = frame(identity, sequence.issue().unwrap(), 2);
    let overflow = fake.schedule(second.clone()).err().unwrap();
    assert_eq!(overflow.reason, PublishError::QueueFull);
    assert_eq!(overflow.event, second);
    assert_eq!(
        fake.publish_scheduled(5),
        Err(PublishError::UnknownScheduledEvent)
    );
    assert!(matches!(fake.try_next_event(), PollEvent::Event(_)));
    assert!(fake.schedule(second).is_ok());
}

#[test]
fn snapshots_have_independent_order_and_do_not_confirm_seek_or_close_stream() {
    let identity = identity();
    let mut receiver = StreamReceiver::new(identity);
    let mut sequence = IdentitySequence::<SnapshotSequence>::default();
    let first = PlaybackEvent::<u8> {
        identity,
        body: EventBody::Snapshot(PlaybackSnapshot {
            sequence: sequence.issue().unwrap(),
            state: SourcePlaybackState::Playing,
            source_position: FrameTimestamp::Unknown,
        }),
    };
    let mut second = first.clone();
    if let EventBody::Snapshot(snapshot) = &mut second.body {
        snapshot.sequence = sequence.issue().unwrap();
    }
    assert!(matches!(
        receiver.accept(second.clone()),
        EventAcceptance::Accepted(_)
    ));
    assert!(matches!(
        receiver.accept(first),
        EventAcceptance::Rejected {
            reason: RejectReason::DuplicateOrReordered,
            ..
        }
    ));
    assert!(matches!(
        receiver.accept(second),
        EventAcceptance::Rejected {
            reason: RejectReason::DuplicateOrReordered,
            ..
        }
    ));
    let frame_id = IdentitySequence::<FrameSequence>::default()
        .issue()
        .unwrap();
    assert!(matches!(
        receiver.accept(frame(identity, frame_id, 1)),
        EventAcceptance::Accepted(_)
    ));
}
#[test]
fn shutdown_can_be_requested_without_installed_media_or_pending_transport() {
    let identity = identity();
    let mut fake =
        ControllableExecutor::<u8>::new(NonZeroUsize::MIN, Arc::new(WakeCounter::default()));
    let envelope = CommandEnvelope {
        id: IdentitySequence::<CommandId>::default().issue().unwrap(),
        command: PlaybackCommand::Shutdown {
            plan: identity.source.plan,
            session: identity.source.session,
        },
    };
    assert_eq!(fake.try_submit(envelope), SubmitOutcome::Accepted);
    assert_eq!(fake.take_command(), Some(envelope));
}
#[test]
fn real_donor_transport_receipt_is_correlated_and_drained_once() {
    use super::receipts::*;
    use player_core::{ExactMediaTransportRequest, PlayerWorker, PlayerWorkerConfig};
    let identity = identity();
    let play = command(identity);
    let mut worker = PlayerWorker::spawn(PlayerWorkerConfig::default()).unwrap();
    let receipt = worker
        .command_sender()
        .exact_media_transport(ExactMediaTransportRequest {
            media_instance_id: identity.source.media,
            action: ExactMediaTransportAction::SetPlaybackIntent {
                intent: PlaybackIntent::StartPlaying,
            },
        })
        .unwrap();
    let mut correlated =
        CorrelatedReceipt::new(play.id, identity, OwnerReceipt::Transport(receipt))
            .ok()
            .unwrap();
    assert_eq!(correlated.identity(), identity);
    assert_eq!(correlated.command(), play.id);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    let outcome = loop {
        let poll = correlated.try_take_outcome();
        if poll != ReceiptPoll::Pending {
            break poll;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "owner outcome timeout"
        );
        std::thread::yield_now();
    };
    assert_eq!(
        outcome,
        ReceiptPoll::Outcome(CommandOutcome::Transport(
            ExactMediaTransportOutcome::StaleInstance {
                requested_media_instance_id: identity.source.media,
                current_media_instance_id: None
            }
        ))
    );
    assert_eq!(correlated.try_take_outcome(), ReceiptPoll::Consumed);
    worker.shutdown().unwrap();
}

#[test]
fn lifecycle_and_capacity_events_work_without_a_media_instance() {
    let identity = identity();
    let mut fake =
        ControllableExecutor::<u8>::new(NonZeroUsize::MIN, Arc::new(WakeCounter::default()));
    for body in [
        WorkerEventBody::CapacityAvailable,
        WorkerEventBody::Terminal(StreamTerminal::Shutdown),
    ] {
        let event = WorkerEvent {
            plan: identity.source.plan,
            session: identity.source.session,
            body,
        };
        assert!(fake.schedule_worker_event(event.clone()).is_ok());
        let overflow = fake.schedule_worker_event(event.clone()).err().unwrap();
        assert_eq!(overflow.reason, PublishError::QueueFull);
        assert_eq!(overflow.event, event);
        fake.publish_scheduled(0).unwrap();
        assert_eq!(fake.try_next_event(), PollEvent::Worker(event));
    }
}

#[test]
fn attaching_wake_hook_reports_already_published_work() {
    let identity = identity();
    let mut fake = ControllableExecutor::new(NonZeroUsize::MIN, Arc::new(WakeCounter::default()));
    publish(
        &mut fake,
        frame(
            identity,
            IdentitySequence::<FrameSequence>::default()
                .issue()
                .unwrap(),
            7,
        ),
    );
    let wake = Arc::new(WakeCounter::default());
    fake.set_wake_hook(wake.clone());
    assert_eq!(wake.0.load(Ordering::Relaxed), 1);
    assert!(matches!(fake.try_next_event(), PollEvent::Event(_)));
}
#[test]
fn rejected_payload_is_released_once_by_original_owner_and_eof_keeps_shown_payload() {
    struct Lease(Arc<AtomicUsize>);
    impl Drop for Lease {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }
    let identity = identity();
    let mut receiver = StreamReceiver::new(identity);
    let drops = Arc::new(AtomicUsize::new(0));
    let mut sequence = IdentitySequence::<FrameSequence>::default();
    let shown = PlaybackEvent {
        identity,
        body: EventBody::Frame(StreamFrame {
            sequence: sequence.issue().unwrap(),
            timestamp: FrameTimestamp::Known(SourceTime::new(Time::ZERO)),
            coverage: None,
            payload: Lease(drops.clone()),
        }),
    };
    let accepted = receiver.accept(shown);
    assert!(matches!(accepted, EventAcceptance::Accepted(_)));
    assert!(matches!(
        receiver.accept(PlaybackEvent::<Lease> {
            identity,
            body: EventBody::Terminal(StreamTerminal::SourceEof)
        }),
        EventAcceptance::Accepted(_)
    ));
    assert_eq!(drops.load(Ordering::Relaxed), 0);
    let late = PlaybackEvent {
        identity,
        body: EventBody::Frame(StreamFrame {
            sequence: sequence.issue().unwrap(),
            timestamp: FrameTimestamp::Unknown,
            coverage: None,
            payload: Lease(drops.clone()),
        }),
    };
    let rejected = receiver.accept(late);
    assert!(matches!(
        rejected,
        EventAcceptance::Rejected {
            reason: RejectReason::Closed,
            ..
        }
    ));
    assert_eq!(drops.load(Ordering::Relaxed), 0);
    drop(rejected);
    assert_eq!(drops.load(Ordering::Relaxed), 1);
    drop(accepted);
    assert_eq!(drops.load(Ordering::Relaxed), 2);
}
#[test]
fn real_donor_seek_receipt_preserves_terminal_refusal_and_instance_check() {
    use super::receipts::*;
    use player_core::{
        ExactTimelineSeekRequest, PlayerWorker, PlayerWorkerConfig, TimelineSeekKind,
        TimelineSeekRequestId,
    };
    let identity = identity();
    let play = command(identity);
    let mut worker = PlayerWorker::spawn(PlayerWorkerConfig::default()).unwrap();
    let sender = worker.command_sender();
    let request = ExactTimelineSeekRequest {
        request_id: TimelineSeekRequestId::new(NonZeroU64::MIN),
        media_instance_id: identity.source.media,
        target: media_core::MediaTime::ZERO,
        kind: TimelineSeekKind::SetPosition,
    };
    let receipt = sender.exact_timeline_seek(request).unwrap();
    let mut correlated = CorrelatedReceipt::new(play.id, identity, OwnerReceipt::Seek(receipt))
        .ok()
        .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    let outcome = loop {
        let poll = correlated.try_take_outcome();
        if poll != ReceiptPoll::Pending {
            break poll;
        }
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    };
    assert_eq!(
        outcome,
        ReceiptPoll::Outcome(CommandOutcome::Seek(
            ExactTimelineSeekOutcome::StaleInstance {
                request_id: request.request_id,
                media_instance_id: request.media_instance_id
            }
        ))
    );
    assert_eq!(correlated.try_take_outcome(), ReceiptPoll::Consumed);
    let receipt = sender.exact_timeline_seek(request).unwrap();
    let mut wrong = identity;
    wrong.source.media = MediaInstanceId::from_non_zero(NonZeroU64::new(2).unwrap());
    assert!(matches!(
        CorrelatedReceipt::new(play.id, wrong, OwnerReceipt::Seek(receipt)),
        Err(ReceiptError::WrongInstance)
    ));
    worker.shutdown().unwrap();
}

#[test]
fn reordered_eof_does_not_hide_late_command_ack_or_seek_refusal() {
    let identity = identity();
    let mut receiver = StreamReceiver::new(identity);
    assert!(matches!(
        receiver.accept(PlaybackEvent::<u8> {
            identity,
            body: EventBody::Terminal(StreamTerminal::SourceEof)
        }),
        EventAcceptance::Accepted(_)
    ));
    let ack = PlaybackEvent::<u8> {
        identity,
        body: EventBody::Ack {
            command: command(identity).id,
            outcome: CommandOutcome::Transport(ExactMediaTransportOutcome::Applied {
                media_instance_id: identity.source.media,
            }),
        },
    };
    assert!(matches!(
        receiver.accept(ack.clone()),
        EventAcceptance::Accepted(_)
    ));
    // Request owner сам дедуплицирует outcome; receiver не вмешивается в его lifecycle.
    assert!(matches!(receiver.accept(ack), EventAcceptance::Accepted(_)));
    assert!(matches!(
        receiver.accept(PlaybackEvent::<u8> {
            identity,
            body: EventBody::SeekRefused(SeekRefusal::EndOfStream)
        }),
        EventAcceptance::Accepted(_)
    ));
    assert!(matches!(
        receiver.accept(frame(
            identity,
            IdentitySequence::<FrameSequence>::default()
                .issue()
                .unwrap(),
            9
        )),
        EventAcceptance::Rejected {
            reason: RejectReason::Closed,
            ..
        }
    ));
    assert!(matches!(
        receiver.accept(PlaybackEvent::<u8> {
            identity,
            body: EventBody::Terminal(StreamTerminal::SourceEof)
        }),
        EventAcceptance::Rejected {
            reason: RejectReason::Closed,
            ..
        }
    ));
}
