//! Functional consumer: независимые fake workers -> stream -> recording surface.
use super::*;
use crate::playback::adapter::{
    InstallPoll, PreparationPoll, PreparedSource, SourcePreparation, SourceRequest, StagedInstall,
    capacity::PhysicalWorkPermit, lifecycle::ReleasePoll,
};
use crate::playback::{
    audio::{AudioFormat, ChannelLayout, fake::FakeAudioOutput},
    protocol::stream::EventAcceptance,
    time::{FrameTimestamp, SourceTime},
};
use crate::{
    editor::DocumentRevision,
    model::{
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::{ClipSpec, Project, Speed, TrackKind},
        settings::ProjectSettings,
        time::{Time, TimeRange},
    },
};
use player_core::{
    InstalledMediaRelease, InstalledMediaReleaseOutcome, MediaInstallCancellationCause,
    MediaInstallCompletion, MediaInstanceId, PlaybackIntentRevision, PlayerWorkerShutdownOutcome,
    PlayerWorkerShutdownRequestOutcome,
};
use std::{
    cell::RefCell,
    collections::VecDeque,
    num::{NonZeroU32, NonZeroU64},
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};
mod admission;
mod audio_clock;
mod delivery;
mod fake;
mod retirement;
mod streaming;
use fake::*;

fn secs(at: f64) -> Time {
    Time::try_from_secs_f64(at).unwrap()
}
fn interval(start: f64, end: f64) -> TimeRange {
    TimeRange::new(secs(start), secs(end)).unwrap()
}
fn project() -> (Project, ClipId, ClipId) {
    let mut project = Project::new(ProjectSettings::default());
    let source = project
        .add_source(MediaSourceSpec::new(
            "same media",
            MediaStreams {
                video: true,
                audio: true,
            },
            secs(40.),
        ))
        .unwrap();
    let track = project.add_track(TrackKind::Video, "video");
    let first = project
        .add_clip(
            track,
            ClipSpec::media_stream(
                "first",
                source,
                MediaKind::Video,
                interval(0., 2.),
                secs(3.),
                Speed::NORMAL,
            ),
        )
        .unwrap();
    let second = project
        .add_clip(
            track,
            ClipSpec::media_stream(
                "second",
                source,
                MediaKind::Video,
                interval(1., 3.),
                secs(10.),
                Speed::from_multiplier(2.).unwrap(),
            ),
        )
        .unwrap();
    (project, first, second)
}
type Scheduler = ProjectScheduler<Factories, TimeSource>;
fn setup(project: &Project, limit: usize) -> (Scheduler, TimeSource, Controls, FakeAudioOutput) {
    let plan = Arc::new(PlaybackPlan::snapshot(project).unwrap());
    let time = TimeSource::default();
    let clock = Arc::new(Mutex::new(
        ProjectClock::new(plan.duration(), time.clone()).unwrap(),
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
    let controls = Controls::default();
    let scheduler = Scheduler::new(
        Factories {
            controls: controls.clone(),
            fail: None,
        },
        identity,
        plan,
        clock,
        NonZeroUsize::new(limit).unwrap(),
        Arc::new(Wake),
    )
    .unwrap();
    let audio = FakeAudioOutput::new(
        AudioFormat {
            sample_rate: NonZeroU32::new(48000).unwrap(),
            layout: ChannelLayout::Stereo,
        },
        1000,
    );
    (scheduler, time, controls, audio)
}
fn drive(s: &mut Scheduler, a: &mut FakeAudioOutput) {
    for _ in 0..16 {
        s.tick(a).unwrap();
    }
}
fn render(s: &mut Scheduler, clip: ClipId) -> u64 {
    match s.poll_source(clip).unwrap() {
        SourcePoll::Stream(EventAcceptance::Accepted(PlaybackEvent {
            body: EventBody::Frame(frame),
            ..
        })) => frame.payload,
        _ => panic!("frame must reach recording surface"),
    }
}
