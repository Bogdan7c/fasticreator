//! Звук попросили длиннее, а лента уже пишется: она становится длиннее вместе с тем, что на ней есть.
use super::*;
use media_engine::snaps::TapeFormat;
use std::sync::mpsc;

const RUN: u64 = 1;
const STEREO: TapeFormat = TapeFormat {
    sample_rate: 96_000,
    channels: 2,
};
/// Десятая доля секунды такого звука.
const TENTH: usize = 19_200;

/// Захват держат наготове ради звука, которого до беды хотят столько.
fn ready(sound_before: Duration, change: impl FnOnce(&mut RecorderSettings)) -> RecorderSettings {
    settings(|own| {
        own.captures.enabled = true;
        own.captures.points = BTreeSet::from([CapturePoint::Frame, CapturePoint::Sound]);
        own.captures.after_frames = 0;
        own.captures.sound_before = sound_before;
        own.captures.sound_after = Duration::from_millis(100);
        change(own);
    })
}

fn tenths(count: u32) -> Duration {
    Duration::from_millis(100) * count
}

/// Снятый звук: сколько в нём десятых долей секунды и с чего он начинается.
fn sound_of(bench: &Bench, asked: FragmentId) -> (usize, f32) {
    let captured = bench.captured(asked);
    let mut sound = captured
        .iter()
        .filter(|piece| piece.note.point == CapturePoint::Sound);
    let sound = sound.next().expect("звук снят");
    let first = sound.content[..4].try_into().unwrap();
    (sound.content.len() / 4 / TENTH, f32::from_le_bytes(first))
}

/// Предысторию продлили с двух десятых до трёх секунд. Что успели услышать до этого, осталось, и беда через две секунды получает всё. А
/// заказ прежний: новый велел бы на паузе перерисовать кадр.
#[test]
fn a_longer_sound_lengthens_the_tape_that_is_already_written() {
    let mut bench = Bench::new(ready(tenths(2), |_| {}));
    let order = bench.captures().order().unwrap();
    let start = Instant::now() - tenths(20);
    let hear = |bench: &Bench, part: u32| {
        let tape = bench.captures().order().unwrap().sound.clone().unwrap();
        let block = vec![part as f32; TENTH];
        tape.hear(&block, RUN, STEREO, start + tenths(part));
    };
    (1..4).for_each(|part| hear(&bench, part));
    bench.black_box.apply(ready(tenths(30), |_| {}));
    assert!(Arc::ptr_eq(&bench.captures().order().unwrap(), &order));
    (4..21).for_each(|part| hear(&bench, part));
    let asked = bench.captures().ask(&CaptureWish::default()).unwrap();
    assert_eq!(sound_of(&bench, asked), (20, 1.0));
}

/// Удлинить ленту — это снова мегабайты. Пока их заводят, окно показывает кадры.
#[test]
fn the_window_shows_frames_while_the_tape_grows() {
    let mut bench = Bench::new(ready(tenths(2), |_| {}));
    let captures = bench.captures();
    let (tell, told) = mpsc::channel();
    let shared = captures.0.clone().unwrap();
    *shared.while_making.lock() = Some(Box::new(move || {
        let (answer, answered) = mpsc::channel();
        thread::spawn(move || {
            captures.window_shows(Shows::TheSame, Screen::Moves);
            answer.send(captures.order().is_some())
        });
        // Стоит стол — не ответит никто, и проверка кончится сроком.
        tell.send(answered.recv_timeout(PATIENCE)).unwrap();
    }));
    bench.black_box.apply(ready(tenths(30), |_| {}));
    assert_eq!(told.try_recv().expect("ленту удлиняли"), Ok(true));
}

/// Всё место заняли кадры, которые держат наготове. Ради ленты старые из них отпускают: они наберутся снова, а отказ остался бы.
#[test]
fn frames_kept_ready_make_room_for_a_longer_tape() {
    let small = |own: &mut RecorderSettings| own.captures.memory_bytes = 1 << 20;
    let mut bench = Bench::new(ready(tenths(1), small));
    (0..60).for_each(|_| bench.show());
    let tape = bench.captures().order().unwrap().sound.clone().unwrap();
    let (before, short) = (bench.captures().status(), tape.bytes());
    assert!(before.card_bytes + short > (1 << 20) - 40_000, "{before:?}");
    bench.black_box.apply(ready(tenths(7), small));
    let after = bench.captures().status();
    assert_eq!((after.refused, after.last_refusal), (0, None));
    assert!(tape.bytes() > short * 3 / 2);
    assert!((1..before.ready_frames).contains(&after.ready_frames));
}

/// Длинная лента не поместилась и без кадров. Об этом сказано один раз, кадры целы, а звук снимают на прежнюю.
#[test]
fn a_tape_that_cannot_grow_goes_on_as_it_was() {
    let small = |own: &mut RecorderSettings| own.captures.memory_bytes = 1 << 20;
    let mut bench = Bench::new(ready(tenths(1), small));
    (0..5).for_each(|_| bench.show());
    let before = bench.captures().status();
    bench.black_box.apply(ready(tenths(50), small));
    let tape = bench.captures().order().unwrap().sound.clone().unwrap();
    tape.hear(&[0.5; TENTH], RUN, STEREO, Instant::now());
    let asked = bench.captures().ask(&CaptureWish::default()).unwrap();
    let after = bench.captures().status();
    assert_eq!(
        (after.refused, after.last_refusal),
        (1, Some(Refusal::NoRoom))
    );
    assert_eq!(after.ready_frames, before.ready_frames);
    assert_eq!(sound_of(&bench, asked), (1, 0.5));
}
