//! Системный микрофон.
use super::{feed::Feed, intake::FeedMaker};
use crate::error::{EngineError, Result};
use cpal::{
    FromSample, SampleFormat, SizedSample,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use std::time::Instant;

fn failure(error: cpal::Error) -> EngineError {
    EngineError::Microphone(error.to_string())
}

/// Включает микрофон, выбранный в системе. Звук идёт, пока жив ответ.
pub(super) fn open(maker: FeedMaker) -> Result<(cpal::Stream, u32)> {
    let device = cpal::default_host()
        .default_input_device()
        .ok_or_else(|| EngineError::Microphone("не найден".into()))?;
    open_on(&device, &maker)
}

fn open_on<D: DeviceTrait>(device: &D, maker: &FeedMaker) -> Result<(D::Stream, u32)> {
    let config = device.default_input_config().map_err(failure)?;
    let stream = match config.sample_format() {
        SampleFormat::F32 => listen::<f32, _>(device, config.config(), maker),
        SampleFormat::I32 => listen::<i32, _>(device, config.config(), maker),
        SampleFormat::I24 => listen::<cpal::I24, _>(device, config.config(), maker),
        SampleFormat::I16 => listen::<i16, _>(device, config.config(), maker),
        other => Err(EngineError::Microphone(format!(
            "неизвестный вид звука {other}"
        ))),
    }?;
    maker.may_listen()?;
    // Вправе не вернуться: ждут его только здесь, в потоке устройства.
    stream.play().map_err(failure)?;
    Ok((stream, config.sample_rate()))
}

fn listen<T, D>(device: &D, config: cpal::StreamConfig, maker: &FeedMaker) -> Result<D::Stream>
where
    T: SizedSample,
    D: DeviceTrait,
    f32: FromSample<T>,
{
    // Об устройстве система рассказывала, сколько хотела. У некоторых оно слушает сразу, как открыто.
    maker.may_open()?;
    let feed = maker.feed(config.sample_rate, config.channels);
    let gauge = maker.gauge.clone();
    device
        .build_input_stream(
            config,
            heard(feed),
            move |error| match error.kind() {
                // Карта продолжит сама, а пропавшее место займёт тишина.
                cpal::ErrorKind::Xrun => gauge.note_skip(),
                // Запись работает и без повышенного приоритета потока.
                cpal::ErrorKind::RealtimeDenied => {}
                _ => gauge.note_failure(failure(error)),
            },
            None, // timeout: ждать открытия сколько нужно
        )
        .map_err(failure)
}

/// Вызов звуковой карты с куском звука. Карта называет, когда этот кусок прозвучал и когда она зовёт программу: разница и
/// есть задержка микрофона. На столько раньше нынешнего мига стоит первый отсчёт куска — иначе весь дубль лёг бы на монтаж
/// позже картинки.
pub(super) fn heard<T>(
    mut feed: Feed,
) -> impl FnMut(&[T], &cpal::InputCallbackInfo) + Send + 'static
where
    T: SizedSample,
    f32: FromSample<T>,
{
    move |input, info| {
        let timestamp = info.timestamp();
        let age = timestamp.callback.duration_since(timestamp.capture);
        let now = Instant::now();
        feed.accept(input, now.checked_sub(age).unwrap_or(now));
    }
}

#[cfg(test)]
mod tests {
    //! Мир меняется, пока система открывает микрофон. Устройство здесь подставное, а порядок вопросов к нему настоящий.
    use super::*;
    use crate::recording::{
        Cutoff, Recorder, RecordingPhase, RecordingRules,
        tests::{folders, scratch},
    };
    use cpal::{
        BufferSize, Data, DeviceDescription, DeviceId, Error, FrameCount, InputCallbackInfo,
        OutputCallbackInfo, StreamConfig, SupportedBufferSize, SupportedStreamConfig,
        SupportedStreamConfigRange,
    };
    use std::{
        fmt,
        hash::{Hash, Hasher},
        result::Result,
        sync::{
            Arc, Mutex,
            atomic::{AtomicBool, Ordering},
            mpsc,
        },
        time::Duration,
    };

    /// О чём просили устройство, по порядку.
    type Asked = Arc<Mutex<Vec<&'static str>>>;

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Step {
        /// Система рассказывает, каким бывает звук.
        Config,
        /// Она открывает устройство.
        Build,
    }

    /// Посреди этого шага случается `meanwhile`.
    struct Slow {
        asked: Asked,
        step: Step,
        meanwhile: Arc<dyn Fn() + Send + Sync>,
        /// Столько отсчётов карта отдаёт раньше, чем система скажет «открыто».
        hears_early: usize,
    }

    impl Slow {
        fn reaches(&self, step: Step) {
            if step == self.step {
                (self.meanwhile)();
            }
        }
    }

    /// Вызов карты живёт, пока открыто устройство.
    struct SlowStream(
        Asked,
        #[expect(dead_code, reason = "держит вызов карты")] Box<dyn Send>,
    );

    impl StreamTrait for SlowStream {
        fn play(&self) -> Result<(), Error> {
            self.0.lock().unwrap().push("play");
            Ok(())
        }

        fn pause(&self) -> Result<(), Error> {
            Ok(())
        }

        fn buffer_size(&self) -> Result<FrameCount, Error> {
            unreachable!("о размере не спрашивают")
        }

        fn now(&self) -> cpal::StreamInstant {
            unreachable!("время отдаёт сам звук")
        }
    }

    impl PartialEq for Slow {
        fn eq(&self, other: &Self) -> bool {
            Arc::ptr_eq(&self.asked, &other.asked)
        }
    }

    impl Eq for Slow {}

    impl Hash for Slow {
        fn hash<H: Hasher>(&self, state: &mut H) {
            self.to_string().hash(state);
        }
    }

    impl fmt::Debug for Slow {
        fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
            out.write_str("подставное устройство")
        }
    }

    impl fmt::Display for Slow {
        fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
            fmt::Debug::fmt(self, out)
        }
    }

    impl DeviceTrait for Slow {
        type SupportedInputConfigs = std::iter::Empty<SupportedStreamConfigRange>;
        type SupportedOutputConfigs = std::iter::Empty<SupportedStreamConfigRange>;
        type Stream = SlowStream;

        fn description(&self) -> Result<DeviceDescription, Error> {
            unreachable!("имени не спрашивают")
        }

        fn id(&self) -> Result<DeviceId, Error> {
            unreachable!("имени не спрашивают")
        }

        fn supported_input_configs(&self) -> Result<Self::SupportedInputConfigs, Error> {
            Ok(std::iter::empty())
        }

        fn supported_output_configs(&self) -> Result<Self::SupportedOutputConfigs, Error> {
            Ok(std::iter::empty())
        }

        fn default_input_config(&self) -> Result<SupportedStreamConfig, Error> {
            self.reaches(Step::Config);
            let sizes = SupportedBufferSize::Unknown;
            Ok(SupportedStreamConfig::new(
                1,
                48_000,
                sizes,
                SampleFormat::F32,
            ))
        }

        fn default_output_config(&self) -> Result<SupportedStreamConfig, Error> {
            unreachable!("звука не играют")
        }

        fn build_input_stream_raw<D, E>(
            &self,
            config: StreamConfig,
            _: SampleFormat,
            mut heard: D,
            _: E,
            _: Option<Duration>,
        ) -> Result<SlowStream, Error>
        where
            D: FnMut(&Data, &InputCallbackInfo) + Send + 'static,
            E: FnMut(Error) + Send + 'static,
        {
            assert_eq!(config.buffer_size, BufferSize::Default);
            self.asked.lock().unwrap().push("build");
            if self.hears_early > 0 {
                let mut sound = vec![0.5_f32; self.hears_early];
                let format = SampleFormat::F32;
                // SAFETY: указатель и длина — одного и того же куска f32, а живёт он дольше вызова.
                let data =
                    unsafe { Data::from_parts(sound.as_mut_ptr().cast(), sound.len(), format) };
                let now = cpal::StreamInstant::new(1_000, 0);
                let (callback, capture) = (now, now);
                let told = cpal::InputStreamTimestamp { callback, capture };
                heard(&data, &InputCallbackInfo::new(told));
            }
            self.reaches(Step::Build);
            Ok(SlowStream(Arc::clone(&self.asked), Box::new(heard)))
        }

        fn build_output_stream_raw<D, E>(
            &self,
            _: StreamConfig,
            _: SampleFormat,
            _: D,
            _: E,
            _: Option<Duration>,
        ) -> Result<SlowStream, Error>
        where
            D: FnMut(&mut Data, &OutputCallbackInfo) + Send + 'static,
            E: FnMut(Error) + Send + 'static,
        {
            unreachable!("звука не играют")
        }
    }

    /// Карта отдала первый кусок ещё во время открытия, человека остановили, а система так и не ответила. Кусок — уже сказанное: он в дубле, и ждать систему для этого не стали. А устройство, о
    /// котором она наконец сказала «открыто», слушать не пускают.
    #[test]
    fn sound_given_before_the_system_answers_is_kept() {
        const EARLY: usize = 4800;
        let home = scratch("cpal-early");
        let asked = Asked::default();
        let (answers, hung) = mpsc::channel::<()>();
        let hung = Mutex::new(hung);
        let device = Slow {
            asked: Arc::clone(&asked),
            step: Step::Build,
            meanwhile: Arc::new(move || {
                let _ = hung.lock().unwrap().recv();
            }),
            hears_early: EARLY,
        };
        let long = Duration::from_secs(30);
        let rules = RecordingRules {
            stock: long,
            confirm_every: Duration::from_millis(20),
            lead_in: Duration::ZERO,
            disk_answers_within: long,
            device_answers_within: long,
        };
        let disk = Arc::new(crate::recording::draft::RealDisk);
        let place = (
            folders(&home),
            disk as Arc<dyn crate::recording::draft::Disk>,
        );
        let cutoff = (Cutoff::never(), Arc::new(|| {}) as crate::recording::Wake);
        let recorder =
            Recorder::start_with(place, rules, cutoff, move |maker| open_on(&device, &maker));
        let until = Instant::now() + long;
        let waits_for = |what: &str, is_so: &dyn Fn() -> bool| {
            while !is_so() {
                assert!(Instant::now() < until, "не дождались: {what}");
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        waits_for("первого звука", &|| recorder.has_speech());
        recorder.finish();
        waits_for("дубля", &|| {
            matches!(recorder.phase(), RecordingPhase::Finished(_))
        });
        let RecordingPhase::Finished(take) = recorder.phase() else {
            unreachable!("дубля только что дождались");
        };
        assert_eq!(take.length.to_samples(48_000), EARLY as i64);
        assert!(take.lost.is_none() && take.interrupted.is_none());
        assert!(recorder.is_microphone_open(), "система ещё не ответила");
        drop(answers);
        waits_for("закрытого устройства", &|| {
            !recorder.is_microphone_open()
        });
        assert_eq!(*asked.lock().unwrap(), ["build"]);
        std::fs::remove_dir_all(home).unwrap();
    }

    #[derive(Clone, Copy, Debug)]
    enum Meanwhile {
        Nothing,
        Forbidden,
        Finished,
        Abandoned,
        TooLate,
    }

    /// Остановили, отняли право, закончили, отменили или вышел срок, пока система рассказывала об устройстве: его не открывают вовсе. То же, пока открывала: слушать оно не начинает.
    #[test]
    fn a_device_is_neither_opened_nor_played_once_it_is_not_wanted() {
        use Meanwhile::{Abandoned, Finished, Forbidden, Nothing, TooLate};
        let soon = Duration::from_millis(300);
        for step in [Step::Config, Step::Build] {
            for what in [Nothing, Forbidden, Finished, Abandoned, TooLate] {
                let home = scratch("cpal");
                let asked = Asked::default();
                let is_forbidden = Arc::new(AtomicBool::new(false));
                let recorder: Arc<Mutex<Option<Recorder>>> = Arc::default();
                let (forbids, own) = (Arc::clone(&is_forbidden), Arc::clone(&recorder));
                let meanwhile = move || match what {
                    Nothing => {}
                    Forbidden => forbids.store(true, Ordering::SeqCst),
                    Finished => own.lock().unwrap().as_ref().unwrap().finish(),
                    Abandoned => own.lock().unwrap().as_ref().unwrap().abandon(),
                    TooLate => std::thread::sleep(soon * 2),
                };
                let device = Slow {
                    asked: Arc::clone(&asked),
                    step,
                    meanwhile: Arc::new(meanwhile),
                    hears_early: 0,
                };
                let mut cutoff = Cutoff::when(move || is_forbidden.load(Ordering::SeqCst));
                if matches!(what, TooLate) {
                    cutoff = cutoff.opens_by(Instant::now() + soon);
                }
                let rules = RecordingRules {
                    stock: soon,
                    confirm_every: soon,
                    lead_in: Duration::ZERO,
                    disk_answers_within: soon * 100,
                    device_answers_within: soon * 100,
                };
                let place = (
                    folders(&home),
                    Arc::new(crate::recording::draft::RealDisk)
                        as Arc<dyn crate::recording::draft::Disk>,
                );
                // Поток записи дойдёт до устройства не раньше, чем запись окажется на своём месте.
                let mut waits = recorder.lock().unwrap();
                let started =
                    Recorder::start_with(place, rules, (cutoff, Arc::new(|| {})), move |maker| {
                        open_on(&device, &maker)
                    });
                *waits = Some(started);
                drop(waits);
                let until = Instant::now() + soon * 30;
                let is_settled = |own: &Recorder| match what {
                    Nothing => own.phase() == RecordingPhase::Recording,
                    _ => matches!(own.phase(), RecordingPhase::Failed(_)),
                };
                while !is_settled(recorder.lock().unwrap().as_ref().unwrap()) {
                    assert!(Instant::now() < until, "{step:?} {what:?}");
                    std::thread::sleep(Duration::from_millis(2));
                }
                let wanted: &[&str] = match (what, step) {
                    (Nothing, _) => &["build", "play"],
                    (_, Step::Config) => &[],
                    (_, Step::Build) => &["build"],
                };
                // Опоздавшее открытие кончается уже после записи.
                std::thread::sleep(soon * u32::from(matches!(what, TooLate)) * 2);
                assert_eq!(*asked.lock().unwrap(), wanted, "{step:?} {what:?}");
                drop(recorder.lock().unwrap().take());
                std::thread::sleep(Duration::from_millis(50));
                let _ = std::fs::remove_dir_all(home);
            }
        }
    }
}
