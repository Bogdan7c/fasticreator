//! Звук вокруг беды: вырезан по времени, не склеен через паузу и прочитан не под чужим замком.
use super::*;
use media_engine::snaps::{SnapRoom, SoundTape, TapeFormat};
use std::sync::mpsc;

const RUN: u64 = 1;
/// Сто отсчётов в секунду, один канал: число отсчёта — его номер.
const SLOW: TapeFormat = TapeFormat {
    sample_rate: 100,
    channels: 1,
};
const STEREO: TapeFormat = TapeFormat {
    sample_rate: 48_000,
    channels: 2,
};
const WINDOW: (Duration, Duration) = (Duration::from_secs(2), Duration::from_secs(1));

fn numbers(from: u32, count: u32) -> Vec<f32> {
    (from..from + count).map(|own| own as f32).collect()
}

/// Начало, длина и конец каждого отрезка вокруг беды, случившейся на `fired` секунде.
fn cut(tape: &SoundTape, journal: &Recorder, start: Instant, fired: f64) -> Vec<(f32, usize, f64)> {
    let at = |seconds: f64| journal.moment(start) + Duration::from_secs_f64(seconds);
    let cut = around(tape.heard(), |at| journal.moment(at), at(fired), WINDOW);
    let told = cut.into_iter().map(|(stretch, until)| {
        let until = until.since(journal.moment(start)).unwrap();
        let until = (until.as_secs_f64() * 100.0).round() / 100.0;
        (stretch.samples[0], stretch.samples.len(), until)
    });
    told.collect()
}

/// Столько до беды и столько после, а не вся лента.
#[test]
fn the_sound_around_the_trouble_is_cut_from_the_tape() {
    let journal = Recorder::new(RecorderSettings::default().rings()).unwrap();
    let tape = SoundTape::of(1000, &SnapRoom::of(1 << 20)).unwrap();
    let start = Instant::now();
    let after = |seconds| start + Duration::from_secs(seconds);
    // Десять секунд звука, сведённые к двадцатой секунде.
    tape.hear(&numbers(0, 1000), RUN, SLOW, after(20));
    let cut = |fired| cut(&tape, &journal, start, fired);
    assert_eq!(cut(17.0), [(500.0, 300, 18.0)]);
    // Звук кончился за секунду до беды: осталась одна секунда из двух.
    assert_eq!(cut(21.0), [(900.0, 100, 20.0)]);
    // А начался через полсекунды после неё.
    assert_eq!(cut(9.5), [(0.0, 50, 10.5)]);
    assert_eq!(cut(80.0), [], "давно тихо");
    assert_eq!(cut(5.0), [], "ещё не звучало");
}

/// Между двумя пусками была пауза в минуту. Звук до неё — не звук перед бедой, а звук по обе стороны короткой паузы остаётся двумя
/// кусками, и у каждого своё время.
#[test]
fn sound_from_before_a_pause_is_not_sold_as_sound_before_the_trouble() {
    let journal = Recorder::new(RecorderSettings::default().rings()).unwrap();
    let tape = SoundTape::of(100_000, &SnapRoom::of(1 << 24)).unwrap();
    let start = Instant::now();
    let after = |ms| start + Duration::from_millis(ms);
    tape.hear(&numbers(0, 200), RUN, SLOW, after(2000));
    tape.hear(&numbers(1000, 50), RUN + 1, SLOW, after(60_500));
    tape.hear(&numbers(2000, 100), RUN + 2, SLOW, after(62_000));
    let cut = |fired| cut(&tape, &journal, start, fired);
    assert_eq!(cut(60.5), [(1000.0, 50, 60.5), (2000.0, 50, 61.5)]);
    assert_eq!(cut(2.0), [(0.0, 200, 2.0)]);
}

fn ready() -> Bench {
    Bench::new(settings(|own| {
        own.captures.enabled = true;
        own.captures.points = BTreeSet::from([CapturePoint::Sound]);
        own.captures.sound_before = Duration::from_millis(500);
        own.captures.sound_after = Duration::from_millis(100);
    }))
}

/// Снятый звук доходит до рекордера той же дорогой, что и кадры.
#[test]
fn sound_that_went_to_the_card_is_captured_with_the_trouble() {
    let bench = ready();
    let order = bench.captures().order().unwrap();
    assert!(order.points.is_empty(), "ради звука кадров не снимают");
    let tape = order.sound.clone().unwrap();
    let block = vec![0.25_f32; 9600];
    tape.hear(&block, RUN, STEREO, Instant::now());
    let asked = bench.captures().ask(&CaptureWish::default()).unwrap();
    thread::sleep(Duration::from_millis(20));
    tape.hear(&block, RUN, STEREO, Instant::now());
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
    let seconds = frames as f64 / 48_000.0;
    let title = format!("Sound sent to the sound card, {seconds:.1} s");
    assert_eq!(captured[0].title, title);
}

/// Съёмку кончает поток окна, а копирует ленту поток, который читает звук: под замком стола остаётся только ссылка на неё.
#[test]
fn the_window_does_not_copy_the_tape() {
    let bench = ready();
    let shared = bench.captures().0.unwrap();
    let mut desk = shared.desk.lock();
    let tape = desk.order().unwrap().sound.clone().unwrap();
    let now = shared.journal.now();
    desk.begin(FragmentId(1), now, now, &CaptureWish::default());
    desk.window_shows(Shows::TheSame, Screen::Stands, now);
    let left: Vec<_> = desk.errands.drain(..).collect();
    let [Errand::Sound { tape: own, .. }] = left.as_slice() else {
        panic!("звук не ждёт потока съёмки");
    };
    assert!(Arc::ptr_eq(own, &tape));
}

/// Кадров ждут долго, а звук нужен лишь за полсекунды вокруг беды. Его забирают в свой срок: пока придут кадры, лента уйдёт далеко вперёд.
/// Заказ от этого прежний: новый велел бы на паузе перерисовать кадр.
#[test]
fn the_sound_does_not_wait_for_the_frames() {
    for is_ready in [true, false] {
        let mut bench = Bench::new(settings(|own| {
            own.captures.enabled = is_ready;
            own.captures.points = BTreeSet::from([CapturePoint::Frame, CapturePoint::Sound]);
            own.captures.sound_before = Duration::from_millis(500);
            own.captures.sound_after = Duration::from_millis(500);
            own.captures.wait = Duration::from_secs(5);
        }));
        let captures = bench.captures();
        let asked = captures.ask(&CaptureWish::default()).unwrap();
        let order = captures.order().unwrap();
        let tape = order.sound.clone().unwrap();
        tape.hear(&vec![0.25; 9600], RUN, STEREO, Instant::now());
        wait_for_sound(&bench, asked);
        assert_eq!(captures.status().taking, 1, "звук ждал кадров");
        assert!(Arc::ptr_eq(&captures.order().unwrap(), &order));
        // Лента пошла дальше и о беде уже не помнит.
        for _ in 0..100 {
            tape.hear(&vec![0.75; 9600], RUN, STEREO, Instant::now());
        }
        (0..3).for_each(|_| bench.show());
        let captured = bench.captured(asked);
        let sound: Vec<_> = captured.iter().filter(|piece| is_sound(piece)).collect();
        assert_eq!((sound.len(), captured.len()), (1, 4));
        assert_eq!(sound[0].content[..4], 0.25_f32.to_le_bytes());
    }
}

/// Видеокарта занята, и чтение первого же снимка стоит дольше, чем помнит лента. Звук беды цел: читают его не там, где ждут видеокарту. А
/// кадры, когда она освободилась, дочитали.
#[test]
fn the_sound_does_not_wait_for_a_busy_card() {
    let mut bench = Bench::new(settings(|own| {
        own.captures.enabled = true;
        own.captures.points = BTreeSet::from([CapturePoint::Frame, CapturePoint::Sound]);
        own.captures.sound_before = Duration::from_millis(500);
        own.captures.sound_after = Duration::from_millis(100);
    }));
    let captures = bench.captures();
    (0..2).for_each(|_| bench.show());
    let tape = captures.order().unwrap().sound.clone().unwrap();
    tape.hear(&vec![0.25; 9600], RUN, STEREO, Instant::now());
    let (tell_begun, begun) = mpsc::channel();
    let (free_the_card, is_card_free) = mpsc::channel::<()>();
    *captures.0.as_ref().unwrap().while_reading.lock() = Some(Box::new(move || {
        tell_begun.send(()).unwrap();
        // Проверка упала — ждать больше некого.
        let _ = is_card_free.recv();
    }));
    let asked = captures.ask(&CaptureWish::default()).unwrap();
    begun.recv_timeout(PATIENCE).expect("снимок читают");
    wait_for_sound(&bench, asked);
    // За это время лента прошла много раз.
    for _ in 0..100 {
        tape.hear(&vec![0.75; 9600], RUN, STEREO, Instant::now());
    }
    (0..3).for_each(|_| bench.show());
    let pictures = |captured: &[Captured]| captured.iter().filter(|piece| !is_sound(piece)).count();
    let kept = bench.black_box.witness().captured(asked).unwrap();
    assert_eq!(pictures(&kept), 0, "видеокарта ещё занята");
    free_the_card.send(()).unwrap();
    let captured = bench.captured(asked);
    let sound: Vec<_> = captured.iter().filter(|piece| is_sound(piece)).collect();
    assert_eq!((sound.len(), pictures(&captured)), (1, 5));
    assert_eq!(sound[0].content[..4], 0.25_f32.to_le_bytes());
}

fn is_sound(piece: &Captured) -> bool {
    piece.note.point == CapturePoint::Sound
}

/// Ждёт, пока звук этой беды окажется у рекордера, даже если сама съёмка ещё идёт.
fn wait_for_sound(bench: &Bench, asked: FragmentId) {
    let witness = bench.black_box.witness();
    let deadline = Instant::now() + PATIENCE;
    while !witness.captured(asked).unwrap().iter().any(is_sound) {
        assert!(Instant::now() < deadline, "звука нет");
        thread::sleep(Duration::from_millis(2));
    }
}

/// Под ленту не хватило места: об этом сказано один раз, а кадры снимают и без звука.
#[test]
fn a_tape_that_does_not_fit_is_refused_aloud() {
    let bench = Bench::new(settings(|own| {
        own.captures.enabled = true;
        own.captures.points = BTreeSet::from([CapturePoint::Frame, CapturePoint::Sound]);
        own.captures.memory_bytes = 1 << 20;
        own.captures.sound_before = Duration::from_secs(5);
    }));
    let order = bench.captures().order().unwrap();
    assert!(order.takes_still() && order.sound.is_none());
    bench.captures().ask(&CaptureWish::default()).unwrap();
    let status = bench.captures().status();
    assert_eq!(
        (status.refused, status.last_refusal),
        (1, Some(Refusal::NoRoom))
    );
}
