//! Съёмка вокруг беды: настоящий рисовальщик, настоящий рекордер, показ изображает проверка.
#![allow(clippy::unwrap_used)]
use super::*;
use crate::black_box::BlackBox;
use media_engine::{
    render::{FrameRenderer, RenderPace},
    snaps::SoundTape,
    test_support::{clip, gpu, own_gpu, range, segment, solid, timeline},
    time::MediaTime,
    timeline::{PixelSize, Timeline, VisualContent, VisualStyle},
};
use recorder::{CaptureLayout, Settings as RecorderSettings, TriggerKind};
use std::time::Instant;
use trace::{Label, Subsystem, Value, Writer};

static WRITER: Label = Label::thread(Subsystem::Tools, "test.captures");
const PATIENCE: Duration = Duration::from_secs(30);
const CLIP: u64 = 7;
const SIZE: PixelSize = PixelSize {
    width: 64,
    height: 36,
};

/// Чёрный ящик, проигрыватель без часов и номер следующего кадра.
struct Bench {
    black_box: BlackBox,
    writer: Writer,
    renderer: FrameRenderer,
    timeline: Timeline,
    next: u32,
}

fn settings(change: impl FnOnce(&mut RecorderSettings)) -> RecorderSettings {
    let mut settings = RecorderSettings::default();
    settings.triggers.after = Duration::ZERO;
    // Собирающий поток не должен отставать от кадров, которые здесь рисуют без пауз.
    settings.pace.collect_every = Duration::from_millis(5);
    settings.captures.before_frames = 2;
    settings.captures.after_frames = 3;
    settings.captures.points = BTreeSet::from([CapturePoint::Frame]);
    change(&mut settings);
    settings
}

impl Bench {
    fn new(settings: RecorderSettings) -> Self {
        Self::on(gpu(), settings)
    }

    fn on(gpu: gpu::Gpu, settings: RecorderSettings) -> Self {
        let journal = Recorder::new(settings.rings()).unwrap();
        let content = VisualContent::Media(segment(solid("808080"), 0.0));
        let mut shown = clip(CLIP, content, VisualStyle::default());
        shown.range = range(0.0, 100.0);
        Self {
            black_box: BlackBox::on(journal.clone(), settings),
            writer: journal.writer(&WRITER).unwrap(),
            renderer: FrameRenderer::new(gpu, RenderPace::Offline),
            timeline: timeline(vec![vec![shown]]),
            next: 0,
        }
    }

    fn captures(&self) -> Captures {
        self.black_box.captures()
    }

    /// Рисует и «показывает» следующий кадр: кадр номер `n` стоит на секунде `n`.
    fn show(&mut self) {
        let at = MediaTime::from_ticks(i64::from(self.next) * media_engine::time::TICKS_PER_SECOND);
        self.next += 1;
        let captures = self.captures();
        self.renderer.snap_next(captures.order());
        let frame = self.renderer.render(&self.timeline, at, SIZE).unwrap();
        captures.shown(frame.snaps);
    }

    /// Записывает беду и ждёт, пока рекордер её закрепит. Номер — её происшествия.
    fn trouble(&self) -> FragmentId {
        let mut event = self.writer.event(&media_engine::journal::FAILED);
        event.value(Value::code(6)).send();
        let deadline = Instant::now() + PATIENCE;
        loop {
            let fragments = self.black_box.status().unwrap().fragments;
            let own = fragments
                .iter()
                .find(|one| one.fired.kind == TriggerKind::Error);
            if let Some(own) = own {
                return own.id;
            }
            assert!(Instant::now() < deadline, "беду не заметили");
            thread::sleep(Duration::from_millis(1));
        }
    }

    fn captured(&self, incident: FragmentId) -> Vec<Captured> {
        assert!(
            self.captures().wait_until_done(PATIENCE),
            "съёмка не кончилась: {:?}",
            self.captures().status()
        );
        self.black_box.witness().captured(incident).unwrap()
    }

    /// Какие кадры сняты.
    fn frames(&self, incident: FragmentId) -> Vec<f64> {
        let captured = self.captured(incident);
        let seconds = captured.iter().filter_map(|piece| piece.note.at_seconds);
        seconds.collect()
    }
}

/// Кадры до беды есть, потому что их держали наготове: два показанных до неё и три после.
#[test]
fn a_ready_capture_keeps_the_frames_before_the_trouble_and_after_it() {
    let mut bench = Bench::new(settings(|own| {
        own.captures.enabled = true;
        own.captures.on_trouble = BTreeSet::from([TriggerKind::Error]);
    }));
    (0..5).for_each(|_| bench.show());
    let ready = bench.captures().status();
    assert!(ready.is_ready && ready.ready_frames >= 2);
    assert!(ready.card_bytes > 0, "снимки ждут на видеокарте");
    let incident = bench.trouble();
    (0..6).for_each(|_| bench.show());
    assert_eq!(bench.frames(incident), [3.0, 4.0, 5.0, 6.0, 7.0]);
    let piece = &bench.captured(incident)[0];
    assert_eq!(piece.content.len(), 64 * 36 * 4);
    let CaptureLayout::Picture { width, pixel, .. } = &piece.note.layout else {
        panic!("снята не картинка");
    };
    assert_eq!((*width, pixel.as_str()), (64, "rgba8"));
}

/// Захват не держали наготове: кадров до беды нет и взять их неоткуда.
#[test]
fn without_readiness_there_are_only_frames_after_the_trouble() {
    let mut bench = Bench::new(settings(|own| {
        own.captures.on_trouble = BTreeSet::from([TriggerKind::Error]);
    }));
    (0..5).for_each(|_| bench.show());
    assert_eq!(bench.captures().status(), CaptureStatus::default());
    let incident = bench.trouble();
    (0..5).for_each(|_| bench.show());
    assert_eq!(bench.frames(incident), [5.0, 6.0, 7.0]);
}

/// Беда, на которую человек съёмки не разрешал, ничего не снимает, а просьба снимает и без разрешения на беды.
#[test]
fn a_trouble_is_captured_only_with_permission_and_a_request_always() {
    let mut bench = Bench::new(settings(|own| {
        own.captures.on_trouble = BTreeSet::from([TriggerKind::DeviceLost]);
    }));
    let incident = bench.trouble();
    assert!(bench.captures().order().is_none());
    (0..4).for_each(|_| bench.show());
    assert_eq!(bench.frames(incident), Vec::<f64>::new());

    let wish = CaptureWish {
        after_frames: Some(1),
        // Больше, чем в настройках, не бывает: сторона остаётся прежней.
        longest_side: Some(4096),
        ..CaptureWish::default()
    };
    let asked = bench.captures().ask(&wish).unwrap();
    assert_eq!(bench.captures().order().unwrap().longest_side.get(), 640);
    (0..4).for_each(|_| bench.show());
    assert_eq!(bench.frames(asked), [4.0]);
    assert!(bench.captures().order().is_none(), "съёмка не кончилась");
}

/// Выключенный захват: ни заказа, ни байта видеопамяти, ни чтения с карты, ни потока.
#[test]
fn a_capture_nobody_asked_for_costs_nothing() {
    let own = own_gpu();
    let mut bench = Bench::on(own.clone(), settings(|_| {}));
    let before = own.told_processor();
    let incident = bench.trouble();
    (0..4).for_each(|_| bench.show());
    assert!(bench.captures().order().is_none());
    assert_eq!(own.memory().used(gpu::Purpose::Capture), 0);
    assert_eq!(own.told_processor(), before);
    assert_eq!(bench.captures().status(), CaptureStatus::default());
    assert_eq!(bench.frames(incident), Vec::<f64>::new());
    let shared = bench.captures().0.unwrap();
    assert!(!locked(&shared.state).is_working);
    // Наготове снимки ждут на видеокарте, а процессор за ними не ходит.
    let ready = settings(|own| own.captures.enabled = true);
    bench.black_box.apply(ready);
    (0..4).for_each(|_| bench.show());
    assert!(own.memory().used(gpu::Purpose::Capture) > 0);
    assert_eq!(own.told_processor(), before);
    // Выключили — видеопамять свободна сразу.
    bench.black_box.apply(settings(|_| {}));
    bench.show();
    own.wait_idle(PATIENCE).unwrap();
    own.tidy();
    assert_eq!(own.memory().used(gpu::Purpose::Capture), 0);
}

/// Места мало: часть снимков не поместилась. Это посчитано и записано, а кадры шли как шли.
#[test]
fn a_full_shelf_refuses_and_counts() {
    let frame = 1 << 20;
    let mut bench = Bench::new(settings(|own| {
        own.captures.memory_bytes = frame;
        own.captures.longest_side = 640;
        own.captures.after_frames = 5;
    }));
    let own = PixelSize {
        width: 640,
        height: 360,
    };
    let asked = bench.captures().ask(&CaptureWish::default()).unwrap();
    for _ in 0..5 {
        let captures = bench.captures();
        bench.renderer.snap_next(captures.order());
        let frame = bench.renderer.render(&bench.timeline, MediaTime::ZERO, own);
        captures.shown(frame.unwrap().snaps);
        // Поток съёмки успевает: здесь проверяют место, а не скорость.
        thread::sleep(Duration::from_millis(20));
    }
    // В мегабайт помещается один кадр в девятьсот килобайт.
    assert_eq!(bench.captured(asked).len(), 1);
    let status = bench.captures().status();
    assert_eq!(
        (status.refused, status.last_refusal),
        (4, Some(Refusal::NoRoom))
    );
}

/// На паузе кадров нет. Съёмка ждёт их не вечно, а потом говорит, что кончилась.
#[test]
fn a_capture_does_not_wait_for_frames_forever() {
    let bench = Bench::new(settings(|own| {
        own.captures.wait = Duration::from_millis(200);
    }));
    let asked = bench.captures().ask(&CaptureWish::default()).unwrap();
    assert_eq!(bench.captures().status().taking, 1);
    assert_eq!(bench.frames(asked), Vec::<f64>::new());
    assert_eq!(bench.captures().status().taking, 0);
}

/// Звук вырезан вокруг события: столько до него и столько после, а не вся лента.
#[test]
fn the_sound_around_the_trouble_is_cut_from_the_tape() {
    let journal = Recorder::new(RecorderSettings::default().rings()).unwrap();
    let tape = SoundTape::of(1000);
    // Сто отсчётов в секунду, один канал; число отсчёта — его номер.
    let block: Vec<f32> = (0..1000).map(|own| own as f32).collect();
    let end = Instant::now();
    tape.hear(&block, (100, 1), end);
    let until = journal.moment(end);
    let window = (Duration::from_secs(2), Duration::from_secs(1));
    let cut = |fired| around(tape.heard(), until, fired, window);
    // Беда за три секунды до конца ленты: ей принадлежат отсчёты с пятисотого по восьмисотый.
    let heard = cut(until - Duration::from_secs(3)).unwrap();
    assert_eq!((heard.samples[0], heard.samples.len()), (500.0, 300));
    // Лента кончилась за секунду до беды: осталась одна секунда из двух.
    let heard = cut(until + Duration::from_secs(1)).unwrap();
    assert_eq!((heard.samples[0], heard.samples.len()), (900.0, 100));
    assert!(cut(until + Duration::from_secs(60)).is_none(), "давно тихо");
}

/// Снятый звук доходит до рекордера той же дорогой, что и кадры.
#[test]
fn sound_that_went_to_the_card_is_captured_with_the_trouble() {
    let bench = Bench::new(settings(|own| {
        own.captures.enabled = true;
        own.captures.points = BTreeSet::from([CapturePoint::Sound]);
        own.captures.sound_before = Duration::from_millis(500);
        own.captures.sound_after = Duration::from_millis(100);
    }));
    let order = bench.captures().order().unwrap();
    assert!(order.points.is_empty(), "ради звука кадров не снимают");
    let tape = order.sound.clone().unwrap();
    let block = vec![0.25_f32; 9600];
    tape.hear(&block, (48_000, 2), Instant::now());
    let asked = bench.captures().ask(&CaptureWish::default()).unwrap();
    thread::sleep(Duration::from_millis(20));
    tape.hear(&block, (48_000, 2), Instant::now());
    let captured = bench.captured(asked);
    assert_eq!(captured.len(), 1);
    let CaptureLayout::Sound {
        sample_rate,
        channels,
        frames,
    } = captured[0].note.layout
    else {
        panic!("снят не звук");
    };
    assert_eq!((sample_rate, channels), (48_000, 2));
    assert!((4800..=9600).contains(&frames), "{frames}");
    assert_eq!(captured[0].content.len() as u64, frames * 8);
    assert_eq!(captured[0].content[..4], 0.25_f32.to_le_bytes());
}

/// По описанию видно, чей это снимок и как понимать его цвет.
#[test]
fn every_point_is_described_well_enough_to_be_read() {
    let mut bench = Bench::new(settings(|own| {
        own.captures.points = BTreeSet::from([CapturePoint::Source, CapturePoint::Clip]);
        own.captures.after_frames = 1;
    }));
    let asked = bench.captures().ask(&CaptureWish::default()).unwrap();
    bench.show();
    let captured = bench.captured(asked);
    let titles: Vec<_> = captured.iter().map(|own| own.title.as_str()).collect();
    assert_eq!(
        titles,
        [
            "Clip 7, just decoded",
            "Clip 7, after its effects and color"
        ]
    );
    for piece in &captured {
        assert_eq!(piece.note.clip, [CLIP]);
        let CaptureLayout::Picture { color, .. } = &piece.note.layout else {
            panic!("снята не картинка");
        };
        let expected = match piece.note.point {
            CapturePoint::Source => ("scene", "linear"),
            _ => ("display", "bt709"),
        };
        assert_eq!((color.stage.as_str(), color.transfer.as_str()), expected);
    }
    // Источник снят в своём размере: предел в 640 точек его не ужал, а клип и так рисовали мелко.
    assert!(captured.iter().all(|piece| piece.note.reduced.is_empty()));
}
