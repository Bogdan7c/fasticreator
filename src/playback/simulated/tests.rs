//! Simulated producer через настоящие scheduler/lifecycle: identity и отказ seek.
use super::*;
use crate::model::ids::ClipId;
use crate::{
    editor::DocumentRevision,
    model::{
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::{ClipSpec, Project, Speed, TrackKind},
        settings::ProjectSettings,
        time::{TICKS_PER_SECOND, Time, TimeRange},
    },
    playback::{
        adapter::SourcePoll,
        audio::{AudioFormat, ChannelLayout, fake::FakeAudioOutput},
        clock::{ClockError, MonotonicTime, ProjectClock},
        plan::PlaybackPlan,
        protocol::{
            DocumentIdentity, EventBody, IdentitySequence, PlanGeneration, PlanIdentity,
            PlaybackEvent, PlaybackWake, SeekEpoch, SubmitOutcome, stream::EventAcceptance,
        },
        scheduler::ProjectScheduler,
        seek::{SeekAcceptance, SeekTarget},
        time::{ProjectTime, SourceTime},
    },
};
use std::{num::NonZeroU32, time::Duration};

struct FixedTime;
impl MonotonicTime for FixedTime {
    fn now(&self) -> Result<Duration, ClockError> {
        Ok(Duration::ZERO)
    }
}
struct Wake;
impl PlaybackWake for Wake {
    fn wake(&self) {}
}
type Scheduler = ProjectScheduler<Factories, FixedTime>;

fn ticks(seconds: i64) -> Time {
    Time::from_ticks(seconds * TICKS_PER_SECOND)
}

/// Два перекрывающихся видео-клипа одного source: оба активны на [1, 2).
fn two_clip_scheduler() -> (Scheduler, FakeAudioOutput, [ClipId; 2], Project) {
    let mut project = Project::new(ProjectSettings::default());
    let source = project
        .add_source(MediaSourceSpec::new(
            "media",
            MediaStreams {
                video: true,
                audio: false,
            },
            ticks(40),
        ))
        .unwrap();
    let track = project.add_track(TrackKind::Video, "video");
    let mut clip = |name: &str, start: i64, end: i64| {
        project
            .add_clip(
                track,
                ClipSpec::media_stream(
                    name,
                    source,
                    MediaKind::Video,
                    TimeRange::new(ticks(start), ticks(end)).unwrap(),
                    Time::ZERO,
                    Speed::NORMAL,
                ),
            )
            .unwrap()
    };
    let first = clip("first", 0, 2);
    let second = clip("second", 1, 3);
    let plan = Arc::new(PlaybackPlan::snapshot(&project).unwrap());
    let clock = Arc::new(Mutex::new(
        ProjectClock::new(plan.duration(), FixedTime).unwrap(),
    ));
    let identity = PlanIdentity {
        document: IdentitySequence::<DocumentIdentity>::default()
            .issue()
            .unwrap(),
        revision: DocumentRevision::INITIAL,
        generation: IdentitySequence::<PlanGeneration>::default()
            .issue()
            .unwrap(),
    };
    let mut scheduler = Scheduler::new(
        Factories::new(SimulationControl::default(), NonZeroUsize::new(8).unwrap()),
        identity,
        plan,
        clock.clone(),
        NonZeroUsize::new(4).unwrap(),
        Arc::new(Wake),
    )
    .unwrap();
    // Оба клипа активны только при позиции 1..2.
    clock
        .lock()
        .unwrap()
        .seek(ProjectTime::new(Time::from_ticks(3 * TICKS_PER_SECOND / 2)))
        .unwrap();
    let mut audio = FakeAudioOutput::new(
        AudioFormat {
            sample_rate: NonZeroU32::new(48_000).unwrap(),
            layout: ChannelLayout::Stereo,
        },
        1000,
    );
    for _ in 0..16 {
        scheduler.tick(&mut audio).unwrap();
    }
    (scheduler, audio, [first, second], project)
}

#[test]
fn simultaneous_instances_get_distinct_media_instance_identities() {
    let (scheduler, _, _, _) = two_clip_scheduler();
    let schedule = scheduler.schedule().unwrap();
    let identities: Vec<_> = schedule
        .visual
        .iter()
        .map(|contribution| contribution.source.expect("installed").media)
        .collect();
    assert_eq!(identities.len(), 2);
    assert_ne!(identities[0], identities[1]);
}

fn target_for(project: &Project, clip: ClipId) -> SeekTarget {
    let plan = PlaybackPlan::snapshot(project).unwrap();
    let playback_clip = plan
        .visual()
        .tracks()
        .iter()
        .flat_map(|track| track.clips())
        .find(|item| item.id() == clip)
        .unwrap();
    SeekAcceptance::default()
        .request(
            playback_clip,
            ProjectTime::new(Time::from_ticks(3 * TICKS_PER_SECOND / 2)),
        )
        .unwrap()
}

/// Отвергнутый seek не меняет эпоху worker-а: последующие кадры остаются в принятой эпохе.
#[test]
fn rejected_seek_does_not_change_worker_epoch() {
    let (mut scheduler, _, [first, _], project) = two_clip_scheduler();
    let mut target = target_for(&project, first);
    target.source = SourceTime::new(Time::from_ticks(-1));
    let outcome = scheduler.seek_source(target).unwrap();
    assert!(
        matches!(outcome, SubmitOutcome::Fatal { .. }),
        "{outcome:?}"
    );
    let mut frame_epoch = None;
    for _ in 0..8 {
        if let SourcePoll::Stream(EventAcceptance::Accepted(PlaybackEvent {
            identity,
            body: EventBody::Frame(_),
        })) = scheduler.poll_source(first).unwrap()
        {
            frame_epoch = Some(identity.seek);
            break;
        }
    }
    assert_eq!(frame_epoch, Some(SeekEpoch::Initial));
}
