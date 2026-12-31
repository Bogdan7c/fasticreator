//! Чьи кадры берёт съёмка и когда ей хватит: на паузе кадр один, а кадры клиентов окну не чета.
use super::*;
use crate::black_box::{FrameClient, Whose};
use protocol::{ClientId, VariantId};
use std::sync::atomic::{AtomicUsize, Ordering};

/// Столько по настройкам ждут кадров. Проверка, которая уложилась в малую долю, их не ждала.
const WAIT: Duration = Duration::from_secs(20);

fn patient(change: impl FnOnce(&mut RecorderSettings)) -> RecorderSettings {
    settings(|own| {
        own.captures.wait = WAIT;
        change(own);
    })
}

fn asked_by(client: u64) -> FrameClient {
    FrameClient {
        client: ClientId(client),
        variant: VariantId(4),
    }
}

impl Bench {
    /// Стоящий кадр нарисован по нынешнему заказу и отдан на экран.
    fn show_still(&mut self) {
        let snaps = self.draw(self.captures().order());
        self.captures()
            .window_shows(Shows::New(snaps), Screen::Stands);
    }

    /// Окно ещё раз нарисовало само себя, а кадр на экране прежний.
    fn stand(&self) {
        self.captures().window_shows(Shows::TheSame, Screen::Stands);
    }

    /// Клиент попросил кадр, и ему его нарисовали.
    fn serve(&mut self, asked: FrameClient) {
        let captures = self.captures();
        let snaps = self.draw(captures.order_for(asked));
        captures.client_got(snaps, asked);
    }

    fn ask(&self, wish: CaptureWish) -> FragmentId {
        self.captures().ask(&wish).unwrap()
    }

    fn turn(&self) -> u64 {
        self.captures().order().unwrap().turn
    }

    /// Съёмка кончилась сама, не дожидаясь срока.
    fn is_over(&self) -> bool {
        self.captures().status().taking == 0
    }
}

/// На паузе снят единственный кадр — и съёмка кончилась сразу, хотя просили три кадра и звук.
#[test]
fn on_a_pause_one_frame_is_enough() {
    let mut bench = Bench::new(patient(|own| {
        own.captures.points = BTreeSet::from([CapturePoint::Frame, CapturePoint::Sound]);
        own.captures.sound_after = WAIT;
    }));
    bench.show_still();
    let asked = bench.ask(CaptureWish::default());
    assert!(bench.captures().order().is_some(), "кадр не попросили");
    assert!(!bench.is_over(), "кадра ещё нет");
    bench.show_still();
    assert!(bench.is_over(), "ждёт кадров, которых не будет");
    assert_eq!(bench.frames(asked), [1.0]);
    assert!(bench.captures().order().is_none());
}

/// Кадр на экране держали наготове: снимать его второй раз незачем, даже если кадров «до» не просили.
#[test]
fn a_ready_still_frame_is_the_capture() {
    let mut bench = Bench::new(patient(|own| own.captures.enabled = true));
    bench.show();
    bench.show_still();
    let turn = bench.turn();
    let wish = CaptureWish {
        before_frames: Some(0),
        ..CaptureWish::default()
    };
    let asked = bench.ask(wish);
    assert!(bench.is_over());
    assert_eq!((bench.frames(asked), bench.turn()), (vec![1.0], turn));
}

/// Кадр, который стоит на экране, по счёту не снимали. Его просят нарисовать заново: один раз, а не на каждый кадр окна.
#[test]
fn a_still_frame_left_out_by_the_count_is_asked_for_once() {
    let mut bench = Bench::new(patient(|own| own.captures.enabled = true));
    bench
        .captures()
        .window_shows(Shows::New(None), Screen::Stands);
    let before = bench.turn();
    let asked = bench.ask(CaptureWish::default());
    assert_eq!(bench.turn(), before + 1, "кадр сам не нарисуется");
    (0..5).for_each(|_| bench.stand());
    assert_eq!(bench.turn(), before + 1);
    bench.show_still();
    assert!(bench.is_over());
    assert_eq!(bench.frames(asked), [0.0]);
}

/// Игру остановили посреди съёмки. Стоящий кадр снят — хватит; не снят — его просят.
#[test]
fn a_pause_in_the_middle_ends_the_capture_with_the_frame_on_screen() {
    let mut bench = Bench::new(patient(|_| {}));
    let asked = bench.ask(CaptureWish::default());
    bench.show();
    bench.stand();
    assert!(bench.is_over());
    assert_eq!(bench.frames(asked), [0.0]);

    let asked = bench.ask(CaptureWish::default());
    bench
        .captures()
        .window_shows(Shows::New(None), Screen::Moves);
    bench.stand();
    assert!(!bench.is_over(), "кадр на экране не снят");
    bench.show_still();
    assert_eq!(bench.frames(asked), [1.0]);
}

/// На паузе окно спит и нового заказа само не увидит. Его будят, когда кадр надо нарисовать, и не будят, когда нечего.
#[test]
fn a_sleeping_window_is_woken_to_draw_the_still_frame() {
    let mut bench = Bench::new(patient(|_| {}));
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&calls);
    bench.captures().attach_window(move || {
        counted.fetch_add(1, Ordering::Relaxed);
    });
    let woken = || calls.swap(0, Ordering::Relaxed);
    bench.stand();
    assert_eq!(woken(), 0);
    bench.ask(CaptureWish::default());
    assert_eq!(woken(), 1);
    bench.stand();
    bench.show_still();
    bench.stand();
    assert!(bench.is_over());
    assert_eq!(woken(), 0, "съёмка кончилась, а окно всё будят");
}

/// Показывать нечего — ждать нечего.
#[test]
fn an_empty_montage_ends_the_capture_at_once() {
    let bench = Bench::new(patient(|_| {}));
    bench.captures().window_shows(Shows::TheSame, Screen::Blank);
    let asked = bench.ask(CaptureWish::default());
    assert!(bench.is_over());
    assert_eq!(bench.frames(asked), Vec::<f64>::new());
}

/// Игра идёт, а кадры почему-то не приходят. Съёмка ждёт их не вечно.
#[test]
fn a_capture_does_not_wait_for_frames_forever() {
    let bench = Bench::new(settings(|own| {
        own.captures.wait = Duration::from_millis(200);
    }));
    let asked = bench.ask(CaptureWish::default());
    assert_eq!(bench.captures().status().taking, 1);
    assert_eq!(bench.frames(asked), Vec::<f64>::new());
    assert!(bench.is_over());
}

/// Кадр, нарисованный для клиента, съёмке окна не достаётся: ни снимка в нём, ни места в счёте он не займёт.
#[test]
fn a_capture_of_the_screen_leaves_the_frames_of_clients_alone() {
    let mut bench = Bench::new(patient(|own| {
        own.captures.enabled = true;
        own.captures.after_frames = 2;
    }));
    let asked = bench.ask(CaptureWish::default());
    assert!(bench.captures().order_for(asked_by(1)).is_none());
    bench.serve(asked_by(1));
    // Даже если снимки в таком кадре есть, они чужие.
    let snaps = bench.draw(bench.captures().order());
    bench.captures().client_got(snaps, asked_by(1));
    assert_eq!(bench.captures().status().ready_frames, 0);
    bench.show();
    bench.show();
    assert_eq!(bench.frames(asked), [2.0, 3.0]);
    let of_window = bench.captured(asked);
    assert!(of_window.iter().all(|own| own.note.drawn_for.is_none()));
}

/// Клиент просил снять свои кадры — снимают только их, и по каждому видно, чей он и какой ветки.
#[test]
fn a_client_gets_its_own_frames_named() {
    let mut bench = Bench::new(patient(|own| own.captures.after_frames = 1));
    let asked = bench.ask(CaptureWish {
        whose: Whose::Client(ClientId(7)),
        ..CaptureWish::default()
    });
    assert!(bench.captures().order().is_none(), "окно тут ни при чём");
    bench.show();
    bench.serve(asked_by(8));
    assert!(!bench.is_over());
    bench.serve(asked_by(7));
    let captured = bench.captured(asked);
    assert_eq!(captured.len(), 1);
    let owner = captured[0].note.drawn_for.unwrap();
    assert_eq!((owner.client, owner.branch), (7, 4));
    let title = "Finished frame, drawn for connection 7, branch 4";
    assert_eq!(captured[0].title, title);
}

/// У программы без окна других кадров нет: беда снимает те, что она рисует клиентам, и они тоже названы.
#[test]
fn without_a_window_a_trouble_takes_the_frames_of_clients() {
    let mut bench = Bench::new(patient(|_| {}));
    let settings = patient(|own| {
        own.captures.enabled = true;
        own.captures.after_frames = 1;
        own.captures.on_trouble = BTreeSet::from([TriggerKind::Error]);
    });
    let journal = Recorder::new(settings.rings()).unwrap();
    bench.writer = journal.writer(&WRITER).unwrap();
    bench.black_box = BlackBox::on(journal, settings);
    bench.serve(asked_by(1));
    let incident = bench.trouble();
    bench.serve(asked_by(2));
    let captured = bench.captured(incident);
    let clients = captured
        .iter()
        .map(|own| own.note.drawn_for.unwrap().client);
    assert_eq!(clients.collect::<Vec<_>>(), [1, 2]);
}

/// Кадр, где названного клипа не видно, в счёт не идёт: следующие ещё покажут его.
#[test]
fn a_frame_without_the_named_clip_does_not_count() {
    let mut bench = Bench::new(patient(|own| {
        own.captures.after_frames = 1;
        own.captures.points = BTreeSet::from([CapturePoint::Clip]);
    }));
    let of = |clip| CaptureWish {
        clip: Some(clip),
        ..CaptureWish::default()
    };
    let (absent, present) = (bench.ask(of(CLIP + 1)), bench.ask(of(CLIP)));
    bench.show();
    assert_eq!(bench.captures().status().taking, 1);
    // На паузе другого кадра не будет, поэтому хватит и этого.
    bench.show_still();
    assert!(bench.is_over());
    assert_eq!(bench.frames(present), [0.0]);
    assert_eq!(bench.frames(absent), Vec::<f64>::new());
}

/// Съёмка разрешена и по кнопке «сберечь», а просит клиент. Снимают его кадры, как он просил, а не то, что в этот миг в окне.
#[test]
fn a_client_gets_its_own_frames_even_when_kept_moments_are_captured_too() {
    let mut bench = Bench::new(patient(|own| {
        own.captures.enabled = true;
        own.captures.on_trouble = BTreeSet::from([TriggerKind::Manual]);
    }));
    (0..3).for_each(|_| bench.show());
    let asked = bench.ask(CaptureWish {
        whose: Whose::Client(ClientId(5)),
        after_frames: Some(2),
        ..CaptureWish::default()
    });
    assert_eq!(bench.captures().status().taking, 1);
    (0..3).for_each(|_| bench.show());
    // Кадры 6 и 7: первые шесть забрало окно.
    (0..3).for_each(|_| bench.serve(asked_by(5)));
    assert_eq!(bench.frames(asked), [6.0, 7.0]);
    // Сама кнопка снимает по-прежнему: то, что в окне.
    let kept = bench.black_box.keep_last(Duration::ZERO).unwrap();
    (0..4).for_each(|_| bench.show());
    assert!(bench.frames(kept).len() >= 3);
}
