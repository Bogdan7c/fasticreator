use super::*;
use crate::playback::audio::{fake::FakeAudioOutput, *};
use std::{cell::Cell, num::NonZeroU32, rc::Rc};
#[derive(Clone)]
struct Wall(Rc<Cell<Duration>>);
impl MonotonicTime for Wall {
    fn now(&self) -> Result<Duration, ClockError> {
        Ok(self.0.get())
    }
}
fn format() -> AudioFormat {
    AudioFormat {
        sample_rate: NonZeroU32::new(48_000).unwrap(),
        layout: ChannelLayout::Stereo,
    }
}
fn position(seconds: i64) -> ProjectTime {
    ProjectTime::new(Time::from_ticks(seconds * TICKS_PER_SECOND))
}
fn setup() -> (ProjectClock<Wall>, FakeAudioOutput, Wall) {
    let wall = Wall(Rc::new(Cell::new(Duration::ZERO)));
    let mut clock = ProjectClock::new(position(10).time(), wall.clone()).unwrap();
    let mut output = FakeAudioOutput::new(format(), 100_000);
    let epoch = clock.use_audio(format()).unwrap();
    output.start_epoch(epoch, format()).unwrap();
    clock.play().unwrap();
    output.set_transport(OutputTransport::Playing).unwrap();
    (clock, output, wall)
}
#[test]
fn two_ports_queued_frames_do_not_move_common_clock() {
    let (mut clock, mut output, wall) = setup();
    let a = output.open_input().unwrap();
    let b = output.open_input().unwrap();
    for port in [a, b] {
        output
            .submit_source_frames(
                port,
                SourceFrames {
                    epoch: clock.audio_epoch().unwrap(),
                    format: format(),
                    frames: 96_000,
                },
            )
            .unwrap();
    }
    wall.0.set(Duration::from_secs(500));
    assert_eq!(clock.poll_audio(&mut output).unwrap().position, position(0));
    output.consume_output(48_000).unwrap();
    assert_eq!(clock.poll_audio(&mut output).unwrap().position, position(1));
    assert_eq!(output.queued_frames(a).unwrap(), 96_000);
    assert_eq!(output.queued_frames(b).unwrap(), 96_000);
    output.close_input(a).unwrap();
    assert_eq!(output.queued_frames(b).unwrap(), 96_000);
}
#[test]
fn silence_monitor_off_and_long_underrun_resume() {
    let (mut clock, mut output, wall) = setup();
    output.consume_gap_silence(48_000).unwrap();
    output.set_monitor(Monitor::Off).unwrap();
    output.consume_output(48_000).unwrap();
    output.underrun().unwrap();
    assert_eq!(
        clock.poll_audio(&mut output).unwrap(),
        ClockSnapshot {
            position: position(2),
            state: ClockState::Buffering
        }
    );
    wall.0.set(Duration::from_secs(10000));
    output.consume_output(480_000).unwrap();
    assert_eq!(clock.poll_audio(&mut output).unwrap().position, position(2));
    output.resume().unwrap();
    clock.poll_audio(&mut output).unwrap();
    output.consume_output(48_000).unwrap();
    assert_eq!(clock.poll_audio(&mut output).unwrap().position, position(3));
}
#[test]
fn seek_epoch_rejects_stale_reports_and_reanchors_position() {
    let (mut clock, mut output, _) = setup();
    output.consume_output(48_000).unwrap();
    let stale = output.consumption().unwrap();
    clock.poll_audio(&mut output).unwrap();
    clock.seek(position(5)).unwrap();
    assert_eq!(
        clock.observe_audio(Ok(stale)),
        Err(ClockError::Audio(AudioError::StaleEpoch))
    );
    assert_eq!(clock.snapshot().unwrap().position, position(5));
    output
        .start_epoch(clock.audio_epoch().unwrap(), format())
        .unwrap();
    output.consume_output(48_000).unwrap();
    assert_eq!(clock.poll_audio(&mut output).unwrap().position, position(6));
}
#[test]
fn mode_switch_preserves_position_and_never_reuses_epoch() {
    let (mut clock, mut output, wall) = setup();
    output.consume_output(48_000).unwrap();
    clock.poll_audio(&mut output).unwrap();
    let stale = output.consumption().unwrap();
    clock.use_monotonic().unwrap();
    output.set_transport(OutputTransport::Stopped).unwrap();
    wall.0.set(Duration::from_secs(2));
    assert_eq!(clock.snapshot().unwrap().position, position(3));
    let epoch = clock.use_audio(format()).unwrap();
    assert_ne!(epoch, stale.epoch);
    output.start_epoch(epoch, format()).unwrap();
    output.set_transport(OutputTransport::Playing).unwrap();
    assert_eq!(clock.poll_audio(&mut output).unwrap().position, position(3));
    output.consume_output(48_000).unwrap();
    assert_eq!(clock.poll_audio(&mut output).unwrap().position, position(4));
}
#[test]
fn absent_disconnect_failure_and_invalid_reports_are_explicit() {
    let (mut clock, mut output, _) = setup();
    for error in [
        AudioError::Absent,
        AudioError::Disconnected,
        AudioError::DeviceFailure,
    ] {
        output.fail(error);
        assert_eq!(clock.poll_audio(&mut output), Err(ClockError::Audio(error)));
        assert_eq!(clock.snapshot().unwrap().state, ClockState::Buffering);
        output.recover();
        clock.poll_audio(&mut output).unwrap();
    }
    output.consume_output(48_000).unwrap();
    clock.poll_audio(&mut output).unwrap();
    let mut report = output.consumption().unwrap();
    report.consumed_frames = 0;
    assert_eq!(
        clock.observe_audio(Ok(report)),
        Err(ClockError::Audio(AudioError::CounterRegression))
    );
    report.format.layout = ChannelLayout::Mono;
    assert_eq!(
        clock.observe_audio(Ok(report)),
        Err(ClockError::Audio(AudioError::FormatMismatch))
    );
    assert_eq!(clock.snapshot().unwrap().position, position(1));
}
#[test]
fn extreme_counter_clamps_eof_and_stops_output() {
    let (mut clock, mut output, _) = setup();
    output.consume_output(u64::MAX).unwrap();
    assert_eq!(output.consume_output(1), Err(AudioError::CounterOverflow));
    assert_eq!(
        clock.poll_audio(&mut output).unwrap(),
        ClockSnapshot {
            position: position(10),
            state: ClockState::Ended
        }
    );
    assert_eq!(output.transport(), OutputTransport::Stopped);
    output.consume_output(1).unwrap();
    assert_eq!(
        clock.poll_audio(&mut output).unwrap().position,
        position(10)
    );
}
#[test]
fn input_errors_preserve_other_ports_and_seek_clears_queues() {
    let (mut clock, mut output, _) = setup();
    let port = output.open_input().unwrap();
    let frames = SourceFrames {
        epoch: clock.audio_epoch().unwrap(),
        format: format(),
        frames: 50_000,
    };
    output.submit_source_frames(port, frames).unwrap();
    assert_eq!(
        output.submit_source_frames(
            port,
            SourceFrames {
                frames: 100_000,
                ..frames
            }
        ),
        Err(AudioError::Backpressure)
    );
    assert_eq!(
        output.submit_source_frames(InputPort(999), frames),
        Err(AudioError::UnknownPort)
    );
    assert_eq!(output.queued_frames(port).unwrap(), 50_000);
    clock.seek(position(2)).unwrap();
    output
        .start_epoch(clock.audio_epoch().unwrap(), format())
        .unwrap();
    assert_eq!(
        output.submit_source_frames(port, frames),
        Err(AudioError::StaleEpoch)
    );
    assert_eq!(output.queued_frames(port).unwrap(), 0);
}
#[test]
fn repeated_poll_preserves_fractional_frames_and_pause_cancels_resume() {
    let (mut clock, mut output, _) = setup();
    for _ in 0..101 {
        output.consume_output(1).unwrap();
        clock.poll_audio(&mut output).unwrap();
    }
    assert_eq!(
        clock.snapshot().unwrap().position.time().ticks(),
        101 * TICKS_PER_SECOND / 48_000
    );
    output.underrun().unwrap();
    clock.poll_audio(&mut output).unwrap();
    clock.pause().unwrap();
    output.set_transport(OutputTransport::Paused).unwrap();
    output.resume().unwrap();
    assert_eq!(
        clock.poll_audio(&mut output).unwrap().state,
        ClockState::Paused
    );
    output.consume_output(48_000).unwrap();
    clock.play().unwrap();
    output.set_transport(OutputTransport::Playing).unwrap();
    output.consume_output(48_000).unwrap();
    assert_eq!(
        clock
            .poll_audio(&mut output)
            .unwrap()
            .position
            .time()
            .ticks(),
        TICKS_PER_SECOND + 101 * TICKS_PER_SECOND / 48_000
    );
}

#[test]
fn redundant_monotonic_switch_observes_elapsed_and_audio_transport_accounts_final_samples() {
    let (mut clock, mut output, wall) = setup();
    output.consume_output(48_000).unwrap();
    assert_eq!(
        clock.pause_audio(&mut output).unwrap().position,
        position(1)
    );
    assert_eq!(output.transport(), OutputTransport::Paused);
    wall.0.set(Duration::from_secs(100));
    output.consume_output(48_000).unwrap();
    clock.play_audio(&mut output).unwrap();
    output.consume_output(48_000).unwrap();
    assert_eq!(clock.poll_audio(&mut output).unwrap().position, position(2));
    clock.use_monotonic().unwrap();
    wall.0.set(Duration::from_secs(102));
    assert_eq!(clock.use_monotonic().unwrap().position, position(4));
}

#[test]
fn absent_audio_and_epoch_exhaustion_preserve_position() {
    let (mut clock, mut output, _) = setup();
    clock.use_monotonic().unwrap();
    assert_eq!(
        clock.poll_audio(&mut output),
        Err(ClockError::Audio(AudioError::Absent))
    );
    clock.use_audio(format()).unwrap();
    clock.audio_epoch_serial = u64::MAX;
    assert_eq!(
        clock.seek(position(3)),
        Err(ClockError::Audio(AudioError::CounterOverflow))
    );
    assert_eq!(clock.snapshot().unwrap().position, position(0));
    assert_eq!(
        clock.use_audio(format()),
        Err(ClockError::Audio(AudioError::CounterOverflow))
    );
}
/// Явный begin_buffering не снимается хорошим audio-отчётом; снять его может
/// только end_buffering, а накопленное за время буферизации потребление не прибавляется.
#[test]
fn explicit_buffering_survives_good_audio_reports_until_end_buffering() {
    let (mut clock, mut output, _) = setup();
    output.consume_output(48_000).unwrap();
    assert_eq!(clock.poll_audio(&mut output).unwrap().position, position(1));
    assert_eq!(
        clock.begin_buffering().unwrap().state,
        ClockState::Buffering
    );
    output.consume_output(48_000).unwrap();
    assert_eq!(
        clock.poll_audio(&mut output).unwrap(),
        ClockSnapshot {
            position: position(1),
            state: ClockState::Buffering
        }
    );
    assert_eq!(
        clock.end_buffering().unwrap(),
        ClockSnapshot {
            position: position(1),
            state: ClockState::Playing
        }
    );
    output.consume_output(48_000).unwrap();
    assert_eq!(clock.poll_audio(&mut output).unwrap().position, position(2));
}

/// Буферизация от underrun по-прежнему снимается самим audio-отчётом.
#[test]
fn audio_caused_buffering_is_still_cleared_by_audio_health() {
    let (mut clock, mut output, _) = setup();
    output.underrun().unwrap();
    assert_eq!(
        clock.poll_audio(&mut output).unwrap().state,
        ClockState::Buffering
    );
    output.resume().unwrap();
    assert_eq!(
        clock.poll_audio(&mut output).unwrap().state,
        ClockState::Playing
    );
}
