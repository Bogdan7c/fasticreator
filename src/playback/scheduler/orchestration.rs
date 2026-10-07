//! Admission и bounded lifecycle turns; не раскрывает внутренности workers.
use super::*;
impl<B: InstanceFactories, T: MonotonicTime + Send + 'static> ProjectScheduler<B, T>
where
    Executor<B>: RetirementOwner + ExternalClockObserver,
{
    pub(super) fn retire_instance(&mut self, clip: ClipId) {
        if let Some(instance) = self.instances.get_mut(&clip).filter(|i| !i.retiring) {
            instance.retiring = true;
            instance.lifecycle.retire_sources();
            if let Some(port) = instance.audio.take() {
                self.closing_ports.insert(clip, port);
            }
        }
    }
    pub(super) fn reconcile(
        &mut self,
        desired: &BTreeSet<ClipId>,
        audio: &mut impl SourceAudioInputs,
        events: &mut Vec<SchedulerEvent<Executor<B>>>,
    ) {
        let inactive: Vec<_> = self
            .instances
            .keys()
            .filter(|clip| !desired.contains(clip))
            .copied()
            .collect();
        for clip in inactive {
            self.retire_instance(clip);
        }
        self.failures.retain(|clip, _| desired.contains(clip));
        self.close_ports(audio, events);
    }
    pub(super) fn close_ports(
        &mut self,
        audio: &mut impl SourceAudioInputs,
        events: &mut Vec<SchedulerEvent<Executor<B>>>,
    ) {
        // Ошибка close сохраняет обязательство. Нельзя открыть замену того же
        // clip, пока старый port ещё принимает/удерживает samples.
        self.closing_ports
            .retain(|&clip, &mut port| match audio.close_input(port) {
                Ok(()) | Err(AudioError::UnknownPort) => false,
                Err(error) => {
                    events.push(SchedulerEvent::Audio { clip, error });
                    true
                }
            });
    }
    pub(super) fn admit(
        &mut self,
        visual: Vec<ClipId>,
        sound: &[ClipId],
        audio: &mut impl SourceAudioInputs,
        events: &mut Vec<SchedulerEvent<Executor<B>>>,
    ) {
        // Порядок admission следует плану. Неактивные workers не prefetch-ятся.
        for clip in visual.into_iter().chain(sound.iter().copied()) {
            if self.instances.contains_key(&clip)
                || self.failures.contains_key(&clip)
                || self.closing_ports.contains_key(&clip)
                || self.capacity.occupied() >= self.capacity.limit()
            {
                continue;
            }
            let port = if sound.contains(&clip) {
                match audio.open_input() {
                    Ok(port) => Some(port),
                    Err(error) => {
                        events.push(SchedulerEvent::Audio { clip, error });
                        continue;
                    }
                }
            } else {
                None
            };
            // Active query строится из этого же плана, поэтому клип обязан найтись.
            // Нарушение инварианта — явная ошибка admission, а не panic.
            let Some(playback_clip) = self
                .plan
                .visual()
                .tracks()
                .iter()
                .chain(self.plan.audio().tracks())
                .flat_map(|track| track.clips())
                .find(|item| item.id() == clip)
            else {
                let error = InstallError::Protocol("active clip is absent from the owned plan");
                if let Some(port) = port {
                    self.closing_ports.insert(clip, port);
                }
                self.failures.insert(clip, error.clone());
                events.push(SchedulerEvent::Admission {
                    clip,
                    result: Err(error),
                });
                continue;
            };
            let bridge = Arc::new(SourceClockBridge::new(
                self.clock.clone(),
                playback_clip.time_mapping(),
            ));
            let result = self
                .factories
                .create(clip, bridge, port)
                .and_then(|factory| {
                    let mut adapter = PlaybackAdapter::with_shared_resources(
                        factory,
                        self.capacity.clone(),
                        self.sessions.clone(),
                        self.wake.clone(),
                    );
                    adapter.replace_plan(self.identity);
                    // Constructor проверил capacity >= 2; отказ всё равно становится
                    // типизированной ошибкой admission, а не panic.
                    let mut lifecycle = PlaybackLifecycle::new(adapter).map_err(|_| {
                        InstallError::Protocol("physical capacity cannot stage a replacement")
                    })?;
                    // QueueFull сохранён lifecycle как latest intent, не factory error.
                    if let Err(error) =
                        lifecycle.prepare_source(self.identity, self.plan.clone(), clip)
                        && error != InstallError::QueueFull
                    {
                        return Err(error);
                    }
                    Ok(Instance {
                        lifecycle,
                        retiring: false,
                        audio: port,
                        transport: None,
                        eof: false,
                        authorization: None,
                        authorization_blocked: false,
                        observed_clock: None,
                        clock_blocked: None,
                    })
                });
            match result {
                Ok(instance) => {
                    self.instances.insert(clip, instance);
                    events.push(SchedulerEvent::Admission {
                        clip,
                        result: Ok(()),
                    });
                }
                Err(error) => {
                    if let Some(port) = port {
                        self.closing_ports.insert(clip, port);
                    }
                    self.failures.insert(clip, error.clone());
                    events.push(SchedulerEvent::Admission {
                        clip,
                        result: Err(error),
                    });
                }
            }
        }
    }
    pub(super) fn poll_instances(
        &mut self,
        state: Option<ClockState>,
        events: &mut Vec<SchedulerEvent<Executor<B>>>,
    ) -> Result<(), SchedulerError> {
        for (&clip, instance) in &mut self.instances {
            let event = instance.lifecycle.poll();
            if !instance.retiring {
                if matches!(
                    &event,
                    LifecycleEvent::CommandRetry {
                        command: CommandEnvelope {
                            command: PlaybackCommand::Seek { .. },
                            ..
                        },
                        outcome: SubmitOutcome::Accepted
                    }
                ) {
                    instance.eof = false;
                    instance.transport = None;
                }
                if let LifecycleEvent::Install(
                    HostEvent::Error { error, .. } | HostEvent::Failed { error, .. },
                ) = &event
                {
                    self.failures.insert(clip, error.clone());
                }
                if matches!(&event, LifecycleEvent::Install(HostEvent::Installed { .. })) {
                    self.failures.remove(&clip);
                }
            }
            let ready = match &event {
                LifecycleEvent::Install(HostEvent::Progress {
                    key,
                    stage: InstallStage::ReadyToCommit,
                }) => Some(*key),
                _ => None,
            };
            if let Some(key) = ready {
                instance.authorization = Some(key);
            }
            if !instance.retiring
                && !instance.authorization_blocked
                && let Some(key) = instance.authorization
            {
                let outcome = instance.lifecycle.authorize_install(key);
                // Ready может быть one-shot. Full не должен терять intent
                // или повторяться без capacity wake; остальные ошибки явные.
                match &outcome {
                    crate::playback::adapter::ControlResult::Error(InstallError::QueueFull) => {
                        instance.authorization_blocked = true
                    }
                    // Прежний control ждёт outcome: authorization остаётся, повтор на
                    // следующем turn; это не отказ установки и не нехватка capacity.
                    crate::playback::adapter::ControlResult::Error(
                        InstallError::ControlPending,
                    ) => {}
                    crate::playback::adapter::ControlResult::Error(error) => {
                        self.failures.insert(clip, error.clone());
                        instance.authorization = None;
                    }
                    _ => instance.authorization = None,
                }
                events.push(SchedulerEvent::Control { clip, outcome });
            }
            events.push(SchedulerEvent::Lifecycle { clip, event });
            if !instance.retiring
                && !instance.eof
                && state.is_some_and(|state| instance.transport != Some(state))
                && let Some(source) = instance.lifecycle.current_source()
            {
                let command = CommandEnvelope {
                    id: self
                        .commands
                        .issue()
                        .map_err(|_| SchedulerError::IdentityExhausted)?,
                    command: PlaybackCommand::Transport {
                        source,
                        action: ExactMediaTransportAction::SetPlaybackIntent {
                            intent: if state == Some(ClockState::Playing) {
                                PlaybackIntent::StartPlaying
                            } else {
                                PlaybackIntent::StartPaused
                            },
                        },
                    },
                };
                let outcome = instance.lifecycle.try_submit_current(command);
                // Целевое состояние считается доставленным только при Accepted либо
                // QueueFull (latest retry тогда принадлежит lifecycle и новую команду
                // порождать не нужно). Absent/NoOp/Disconnected/Fatal ничего не доставили:
                // transport остаётся прежним, и следующий turn попробует снова.
                if matches!(
                    outcome,
                    SubmitOutcome::Accepted | SubmitOutcome::QueueFull(_)
                ) {
                    instance.transport = state;
                }
                events.push(SchedulerEvent::Transport { clip, outcome });
            }
        }
        self.instances.retain(|_, instance| {
            let state = instance.lifecycle.snapshot();
            !(instance.retiring
                && state.active == 0
                && state.cancelling == 0
                && state.retiring == 0)
        });
        Ok(())
    }
}
