//! Управляемые source factories/workers; никакого реального decode или GPU.
use super::*;
#[derive(Clone, Default)]
pub(super) struct TimeSource(pub(super) Arc<AtomicU64>);
impl MonotonicTime for TimeSource {
    fn now(&self) -> Result<Duration, ClockError> {
        Ok(Duration::from_millis(self.0.load(Ordering::Relaxed)))
    }
}
pub(super) struct Wake;
impl PlaybackWake for Wake {
    fn wake(&self) {}
}
#[derive(Default)]
pub(super) struct Control {
    pub(super) discarded: Vec<u64>,
    pub(super) requests: usize,
    pub(super) releases: usize,
    pub(super) commands: Vec<CommandEnvelope>,
    pub(super) events: VecDeque<PollEvent<u64>>,
    pub(super) paused: bool,
    pub(super) authorize_full: bool,
    pub(super) authorizations: usize,
    pub(super) leases: usize,
    pub(super) track_frame_leases: bool,
    pub(super) notifications: usize,
    pub(super) notification_full: bool,
    pub(super) notification_disconnected: bool,
    pub(super) seek_full: bool,
    pub(super) seek_disconnected: bool,
    pub(super) transport_disconnected: bool,
    pub(super) discard_failure: bool,
}
pub(super) type Controls = Rc<RefCell<BTreeMap<ClipId, Rc<RefCell<Control>>>>>;
pub(super) struct Factories {
    pub(super) controls: Controls,
    pub(super) fail: Option<InstallError>,
}
pub(super) struct Factory {
    control: Rc<RefCell<Control>>,
    clock: Arc<dyn ExternalPresentationClock>,
    clip: ClipId,
}
impl InstanceFactories for Factories {
    type Factory = Factory;
    fn create(
        &mut self,
        clip: ClipId,
        clock: Arc<dyn ExternalPresentationClock>,
        _: Option<InputPort>,
    ) -> Result<Factory, InstallError> {
        if let Some(error) = self.fail.take() {
            return Err(error);
        }
        let control = Rc::new(RefCell::new(Control::default()));
        self.controls.borrow_mut().insert(clip, control.clone());
        Ok(Factory {
            control,
            clock,
            clip,
        })
    }
}
struct Candidate {
    factory: Factory,
    request: SourceRequest,
    work: PhysicalWorkPermit,
    authorized: bool,
    ready_sent: bool,
    cancelled: bool,
}
impl SourceFactory for Factory {
    type Executor = Worker;
    fn prepare(
        &mut self,
        request: SourceRequest,
        work: PhysicalWorkPermit,
        _: WakeHook,
    ) -> Result<Box<dyn SourcePreparation<Worker>>, InstallError> {
        self.control.borrow_mut().requests += 1;
        Ok(Box::new(Candidate {
            factory: Factory {
                control: self.control.clone(),
                clock: self.clock.clone(),
                clip: self.clip,
            },
            request,
            work,
            authorized: false,
            ready_sent: false,
            cancelled: false,
        }))
    }
}
impl SourcePreparation<Worker> for Candidate {
    fn try_prepare(&mut self) -> PreparationPoll<Worker> {
        if self.cancelled {
            return PreparationPoll::Cancelled(MediaInstallCancellationCause::Superseded);
        }
        PreparationPoll::Prepared(Box::new(Candidate {
            factory: Factory {
                control: self.factory.control.clone(),
                clock: self.factory.clock.clone(),
                clip: self.factory.clip,
            },
            request: self.request.clone(),
            work: self.work.clone(),
            authorized: false,
            ready_sent: false,
            cancelled: false,
        }))
    }
    fn cancel(&mut self, _: MediaInstallCancellationCause) {
        self.cancelled = true;
    }
}
impl PreparedSource<Worker> for Candidate {
    fn assemble(self: Box<Self>) -> Result<Box<dyn StagedInstall<Worker>>, InstallError> {
        Ok(self)
    }
}
impl StagedInstall<Worker> for Candidate {
    fn try_next_install(&mut self) -> InstallPoll {
        if self.cancelled {
            return InstallPoll::Completed(MediaInstallCompletion::Cancelled {
                request_id: self.request.install,
                cause: MediaInstallCancellationCause::Superseded,
            });
        }
        if !self.authorized {
            if self.ready_sent {
                return InstallPoll::Pending;
            }
            self.ready_sent = true;
            return InstallPoll::ReadyToCommit;
        }
        InstallPoll::Completed(MediaInstallCompletion::Installed {
            request_id: self.request.install,
            media_instance_id: MediaInstanceId::from_non_zero(NonZeroU64::new(1).unwrap()),
            applied_intent_revision: PlaybackIntentRevision::INITIAL,
            applied_intent: PlaybackIntent::StartPaused,
        })
    }
    fn authorize(&mut self) -> Result<(), InstallError> {
        let mut control = self.factory.control.borrow_mut();
        control.authorizations += 1;
        if control.authorize_full {
            return Err(InstallError::QueueFull);
        }
        self.authorized = true;
        Ok(())
    }
    fn cancel(&mut self, _: MediaInstallCancellationCause) -> Result<(), InstallError> {
        self.cancelled = true;
        Ok(())
    }
    fn into_executor(self: Box<Self>, source: SourceIdentity) -> Worker {
        Worker {
            control: self.factory.control,
            clock: self.factory.clock,
            source,
            frames: IdentitySequence::default(),
            _work: self.work,
        }
    }
}
pub(super) struct Worker {
    control: Rc<RefCell<Control>>,
    clock: Arc<dyn ExternalPresentationClock>,
    source: SourceIdentity,
    frames: IdentitySequence<FrameSequence>,
    _work: PhysicalWorkPermit,
}
impl PlaybackExecutor for Worker {
    type Frame = u64;
    fn set_wake_hook(&mut self, _: WakeHook) {}
    fn try_submit(&mut self, command: CommandEnvelope) -> SubmitOutcome {
        let mut control = self.control.borrow_mut();
        control.commands.push(command);
        if matches!(command.command, PlaybackCommand::Transport { .. })
            && control.transport_disconnected
        {
            return SubmitOutcome::Disconnected(command);
        }
        if matches!(command.command, PlaybackCommand::Seek { .. }) {
            if control.seek_full {
                return SubmitOutcome::QueueFull(command);
            }
            if control.seek_disconnected {
                return SubmitOutcome::Disconnected(command);
            }
        }
        SubmitOutcome::Accepted
    }
    fn try_next_event(&mut self) -> PollEvent<u64> {
        if let Some(event) = self.control.borrow_mut().events.pop_front() {
            return event;
        }
        if self.control.borrow().paused {
            return PollEvent::Idle;
        }
        let position = match self.clock.position_at(Instant::now()) {
            Ok(position) => position.source_position,
            Err(error) => return PollEvent::Fatal(error),
        };
        let ticks = (position.as_nanos() * crate::model::time::TICKS_PER_SECOND as u128
            / 1_000_000_000) as i64;
        PollEvent::Event(PlaybackEvent {
            identity: StreamIdentity {
                source: self.source,
                seek: SeekEpoch::Initial,
            },
            body: EventBody::Frame(StreamFrame {
                sequence: self.frames.issue().unwrap(),
                timestamp: FrameTimestamp::Known(SourceTime::new(Time::from_ticks(ticks))),
                coverage: None,
                payload: position.as_millis() as u64,
            }),
        })
    }
}
impl ExternalClockObserver for Worker {
    fn notify_clock_changed(&mut self) -> ClockNotification {
        let mut control = self.control.borrow_mut();
        control.notifications += 1;
        if control.notification_disconnected {
            ClockNotification::Disconnected
        } else if control.notification_full {
            ClockNotification::Full
        } else {
            ClockNotification::Accepted
        }
    }
}
impl RetirementOwner for Worker {
    fn poll_release(&mut self, release: InstalledMediaRelease) -> ReleasePoll {
        let mut c = self.control.borrow_mut();
        c.releases += 1;
        c.paused = true;
        ReleasePoll::Outcome(InstalledMediaReleaseOutcome::Applied {
            media_instance_id: release.media_instance_id,
        })
    }
    fn poll_shutdown(&mut self) -> PlayerWorkerShutdownOutcome {
        PlayerWorkerShutdownOutcome::Completed {
            request: PlayerWorkerShutdownRequestOutcome::CommandAndCancellationAccepted,
        }
    }
    fn outstanding_leases(&self) -> usize {
        self.control.borrow().leases
    }
    fn discard_frame(&mut self, frame: u64) -> Result<(), player_core::PlayerError> {
        let mut control = self.control.borrow_mut();
        control.discarded.push(frame);
        if control.track_frame_leases {
            control.leases = control.leases.checked_sub(1).expect("выданный frame lease");
        }
        if control.discard_failure {
            Err(player_core::PlayerError::new(
                player_core::PlayerErrorKind::RuntimeError,
                "controlled release failure",
            ))
        } else {
            Ok(())
        }
    }
}
