//! Команды transport/seek помечаются доставленными только по реальному исходу submit.
use super::*;

fn transport_commands(control: &Rc<RefCell<Control>>) -> usize {
    control
        .borrow()
        .commands
        .iter()
        .filter(|c| matches!(c.command, PlaybackCommand::Transport { .. }))
        .count()
}

/// Disconnected/Fatal/Absent/NoOp ничего не доставили: transport не считается применённым,
/// и когда executor снова принимает команды, следующий turn доставляет её.
#[test]
fn undelivered_transport_command_is_retried_on_a_later_turn() {
    let (project, first, _) = project();
    let (mut s, _, controls, mut audio) = setup(&project, 4);
    // Установка без доставки transport: Disconnected на любые Transport-команды.
    s.tick(&mut audio).unwrap();
    controls.borrow()[&first]
        .borrow_mut()
        .transport_disconnected = true;
    drive(&mut s, &mut audio);
    let control = controls.borrow()[&first].clone();
    let attempts_while_broken = transport_commands(&control);
    assert!(attempts_while_broken >= 1, "попытка доставки была");

    control.borrow_mut().transport_disconnected = false;
    drive(&mut s, &mut audio);
    let delivered = transport_commands(&control);
    assert!(
        delivered > attempts_while_broken,
        "после восстановления команда должна быть доставлена повторно"
    );
    // Принятая команда больше не повторяется.
    drive(&mut s, &mut audio);
    assert_eq!(transport_commands(&control), delivered);
}

fn clip_target(project: &Project, clip: ClipId) -> crate::playback::seek::SeekTarget {
    let plan = PlaybackPlan::snapshot(project).unwrap();
    let playback_clip = plan
        .visual()
        .tracks()
        .iter()
        .flat_map(|track| track.clips())
        .find(|item| item.id() == clip)
        .unwrap();
    crate::playback::seek::SeekAcceptance::default()
        .request(
            playback_clip,
            crate::playback::time::ProjectTime::new(secs(0.5)),
        )
        .unwrap()
}

fn mark_source_eof(s: &mut Scheduler, controls: &Controls, clip: ClipId) {
    let source = s.schedule().unwrap().visual[0].source.unwrap();
    controls.borrow()[&clip]
        .borrow_mut()
        .events
        .push_back(PollEvent::Event(PlaybackEvent {
            identity: StreamIdentity {
                source,
                seek: SeekEpoch::Initial,
            },
            body: EventBody::Terminal(StreamTerminal::SourceEof),
        }));
    s.poll_source(clip).unwrap();
    assert!(s.schedule().unwrap().visual[0].source_eof);
}

/// EOF сбрасывается только если seek принят либо удержан для retry; при Disconnected
/// seek не доставлен и EOF старой эпохи остаётся наблюдаемым.
#[test]
fn source_eof_survives_undelivered_seek_and_is_reset_by_accepted_or_full_seek() {
    let (project, first, _) = project();
    let (mut s, _, controls, mut audio) = setup(&project, 4);
    drive(&mut s, &mut audio);
    mark_source_eof(&mut s, &controls, first);
    let target = clip_target(&project, first);

    controls.borrow()[&first].borrow_mut().seek_disconnected = true;
    assert!(matches!(
        s.seek_source(target).unwrap(),
        SubmitOutcome::Disconnected(_)
    ));
    assert!(s.schedule().unwrap().visual[0].source_eof);

    {
        let control = controls.borrow()[&first].clone();
        let mut control = control.borrow_mut();
        control.seek_disconnected = false;
        control.seek_full = true;
    }
    assert!(matches!(
        s.seek_source(target).unwrap(),
        SubmitOutcome::QueueFull(_)
    ));
    assert!(!s.schedule().unwrap().visual[0].source_eof);
    // Принятый seek тоже оставляет EOF сброшенным.
    controls.borrow()[&first].borrow_mut().seek_full = false;
    assert_eq!(s.seek_source(target).unwrap(), SubmitOutcome::Accepted);
    assert!(!s.schedule().unwrap().visual[0].source_eof);
}
