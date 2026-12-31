//! Глубокий захват в живом окне: кадры настоящего проигрывателя сняты изнутри, когда их уже отдали на экран.
use super::*;
use crate::{
    black_box::{CaptureWish, Screen, Shows},
    state::player::TransportAction,
};
use egui::accesskit::Toggled;
use egui_kittest::kittest::NodeT as _;
use media_engine::{
    render::{FrameRenderer, RenderPace},
    snaps::{FrameSnaps, TapeFormat},
    test_support as scene,
    time::MediaTime,
    timeline::{
        Mask, MaskAnchor, MaskOperation, MaskShape, Matter, MatterContent, MatterFlow, MatterLook,
        MatterSource, MatterTexture, Moment, PixelSize, VisualContent, VisualStyle,
    },
};
use recorder::{CaptureLayout, CapturePoint, FragmentId};
use std::{collections::BTreeSet, sync::mpsc};
use trace::FrameTrace;

/// Длиннее любого ожидания: игра не кончится раньше проверки.
const LENGTH: f64 = 600.0;

/// Окно с настоящим проигрывателем и фигурой на экране.
struct Stage {
    bench: Bench,
    gpu: Gpu,
    /// Проигрыватель зовёт окно, когда нарисовал очередной кадр.
    drawn: mpsc::Receiver<()>,
    /// Метка кадра, ещё не ушедшая на экран: так же хранит её рисовальщик окна.
    carries: Option<FrameTrace>,
    /// Кадры, которые вывод принял, по порядку.
    accepted: Vec<FrameId>,
}

/// Берёт ли вывод кадр окна: при смене размера или без места на экране он отказывается.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Output {
    Accepts,
    Refuses,
}

fn stage(settings: BlackBoxSettings) -> Stage {
    let mut bench = Bench::new(settings);
    let gpu = media_engine::test_support::own_gpu();
    let (tell, drawn) = mpsc::channel();
    let wake = move || {
        // Проверка кончилась раньше проигрывателя: считать его кадры больше некому.
        let _nobody_waits = tell.send(());
    };
    let playback = EnginePlayback::new(gpu.clone(), Arc::new(wake)).unwrap();
    let app = bench.window.app();
    app.playback.use_device(Box::new(playback));
    app.replace_document(Project::new(Default::default()), DocumentOrigin::New);
    let length = Time::try_from_secs_f64(LENGTH).unwrap();
    let range = TimeRange::new(Time::ZERO, length).unwrap();
    let spec = ClipSpec::shape(Shape::new(ShapeKind::Rectangle), range);
    app.apply_command(EditorCommand::ConnectClip { spec });
    Stage {
        bench,
        gpu,
        drawn,
        carries: None,
        accepted: Vec::new(),
    }
}

impl Stage {
    /// Шаги окна вместе с показом.
    fn run(&mut self, what: &str, ready: impl Fn(&mut EditorApp) -> bool) {
        let deadline = Instant::now() + PATIENCE;
        while !ready(self.bench.window.app()) {
            assert!(Instant::now() < deadline, "не дождались: {what}");
            thread::sleep(Duration::from_millis(5));
            self.show(Output::Accepts);
        }
    }

    /// Кадр окна и ответ вывода — всё так же, как в `shell`. Говорит, пришёл ли в окно новый кадр превью.
    fn show(&mut self, output: Output) -> bool {
        self.bench.window.harness.step();
        let app = self.bench.window.app();
        let fresh = app.take_frame_to_carry();
        self.carries = fresh.or(self.carries);
        if output == Output::Accepts {
            app.frame_is_queued();
            let shown = self.carries.take().and_then(|trace| trace.frame);
            self.accepted.extend(shown);
        }
        fresh.is_some()
    }

    fn play(&mut self) {
        let toggle = TransportAction::TogglePlayback;
        self.bench.window.app().route_playback_transport(toggle);
    }

    /// Меняет то, откуда берут картинку. К проигрывателю это идёт той же дверью, что и заказ на съёмку, но картинка от этого другая, и готовые
    /// кадры выбрасывают. За самими кадрами окно при этом не приходит.
    fn change_sources(&mut self) {
        let app = self.bench.window.app();
        app.change_settings(|own| own.proxies.in_use = !own.proxies.in_use);
        app.sync_playback_plan();
    }

    /// Ждёт кадра, который лежит впрок. Сначала запас выбрасывают: тогда место в нём есть, следующие кадры непременно нарисуют, а окно их не
    /// заберёт, потому что не приходит.
    fn wait_for_a_ready_frame(&mut self) {
        self.drawn.try_iter().for_each(drop);
        self.change_sources();
        // Первым может отозваться кадр, начатый до перемены: он уже никому не нужен. Второй заказан после неё.
        for _ in 0..2 {
            self.drawn
                .recv_timeout(PATIENCE)
                .expect("кадр впрок не нарисовали");
        }
    }

    fn ask(&mut self) -> FragmentId {
        let captures = self.bench.window.app().black_box.captures();
        captures.ask(&CaptureWish::default()).unwrap()
    }

    fn captured(&mut self, incident: FragmentId) -> Vec<recorder::Captured> {
        self.run("съёмка закончена", |app| {
            app.black_box.captures().status().taking == 0
        });
        let black_box = &self.bench.window.app().black_box;
        assert!(black_box.captures().wait_until_done(PATIENCE));
        black_box.witness().captured(incident).unwrap()
    }
}

/// На паузе просьба перерисовывает показанный кадр, снимает его и на этом кончается: ждать, пока человек сдвинет плейхед или пройдёт
/// срок, не нужно, даже если просили три кадра и каждый сотый по счёту.
#[test]
fn a_request_takes_the_still_frame_on_screen() {
    let mut stage = stage(quick(|own| {
        own.captures.wait = PATIENCE * 10;
        own.captures.every_frame = 100;
        own.captures.points = BTreeSet::from([CapturePoint::Frame, CapturePoint::Clip]);
    }));
    stage.run("кадр на экране", |app| {
        !app.playback.awaits_frame()
    });
    assert_eq!(stage.gpu.memory().used(gpu::Purpose::Capture), 0);
    let incident = stage.ask();
    let captured = stage.captured(incident);
    let points: Vec<_> = captured.iter().map(|own| own.note.point).collect();
    assert_eq!(points, [CapturePoint::Clip, CapturePoint::Frame]);
    let shown = &captured[1];
    let CaptureLayout::Picture { width, height, .. } = shown.note.layout else {
        panic!("снята не картинка");
    };
    assert_eq!(shown.content.len() as u32, width * height * 4);
    assert!(shown.content.iter().any(|byte| *byte > 0), "кадр пуст");
    // Кадр остаётся на экране, а снимки его прочитаны и видеопамяти больше не держат.
    let captures = stage.bench.window.app().black_box.captures();
    assert_eq!(captures.status().card_bytes, 0);
    // Захват кончился, и кадры снова идут без снимков.
    assert!(
        stage
            .bench
            .window
            .app()
            .black_box
            .captures()
            .order()
            .is_none()
    );
}

/// Пока захват держат наготове, у происшествия идущей игры сняты и кадры до него. Каждый отдан окну раньше, чем снимок ушёл с
/// видеокарты.
#[test]
fn a_ready_capture_has_the_frames_the_person_saw_before() {
    let mut stage = stage(quick(|own| {
        own.captures.enabled = true;
        own.captures.before_frames = 2;
        own.captures.after_frames = 2;
        own.captures.longest_side = 64;
        own.captures.points = BTreeSet::from([CapturePoint::Frame]);
    }));
    stage.run("кадры наготове", |app| {
        app.black_box.captures().status().ready_frames > 0
    });
    stage.play();
    stage.run("игра идёт", |app| {
        app.black_box.captures().status().ready_frames >= 3
    });
    // Процессор ещё не прочёл ни одного снимка: они ждут на видеокарте.
    assert_eq!(stage.gpu.told_processor(), 0);
    let incident = stage.ask();
    let captured = stage.captured(incident);
    assert_eq!(captured.len(), 4);
    let at: Vec<_> = captured
        .iter()
        .filter_map(|piece| piece.note.at_seconds)
        .collect();
    assert!(at.is_sorted(), "{at:?}");
    let taken: Vec<_> = captured.iter().map(|piece| piece.note.taken).collect();
    let status = stage.bench.window.app().black_box.status().unwrap();
    let fired = status.fragments[0].fired.at;
    let before = taken.iter().filter(|at| **at <= fired).count();
    assert_eq!(before, 2, "{taken:?} и {fired:?}");
}

/// Съёмка посреди игры: заказ появился, остался ради звука и ушёл. Ни один готовый кадр из-за этого не выброшен, и у происшествия нет
/// заминки, которую устроил бы сам захват.
#[test]
fn a_capture_during_playback_throws_away_no_ready_frame() {
    static WINDOW: Label = Label::thread(Subsystem::Tools, "test.capturing_window");
    let shared = shared_journal(&BlackBoxSettings::default());
    shared.journal.set_every_level(trace::Level::Telemetry);
    trace::name_thread(&WINDOW);
    let mut stage = stage(quick(|own| {
        own.captures.after_frames = 2;
        own.captures.longest_side = 64;
        own.captures.sound_after = Duration::from_millis(300);
        own.captures.points = BTreeSet::from([CapturePoint::Frame, CapturePoint::Sound]);
    }));
    // Запас выбрасывает тот, кто меняет заказ, а это окно: чужих записей здесь нет.
    let thrown_away = |since| {
        let kept = shared.journal.last(Duration::from_secs(600));
        let own = kept.records().filter(|own| own.written >= since);
        let own = own.filter(|own| own.role == Some(&WINDOW) && own.is(&engine::UNUSED));
        own.count()
    };
    stage.run("кадр на экране", |app| {
        !app.playback.awaits_frame()
    });
    stage.play();
    let quarter = MediaTime::from_secs_f64(0.25);
    stage.run("игра идёт", move |app| {
        app.playback.position() > quarter
    });
    // Заказ доходит до проигрывателя, пока кадр лежит впрок: при пустом запасе и выбрасывать было бы нечего.
    stage.wait_for_a_ready_frame();
    let since = shared.journal.now();
    let incident = stage.ask();
    stage.bench.window.app().sync_playback_plan();
    let captured = stage.captured(incident);
    let frames = captured
        .iter()
        .filter(|own| own.note.point == CapturePoint::Frame);
    assert_eq!(frames.count(), 2);
    stage.run("заказ снят", |app| {
        app.black_box.captures().order().is_none() && app.playback.is_running()
    });
    assert_eq!(thrown_away(since), 0, "захват выбросил готовые кадры");
    // Перемена, от которой картинка другая, запас выбрасывает, и счётчик это видит. Окно между двумя переменами за кадрами не приходит: пришло
    // бы — забрало бы подошедшие, и на занятой машине выбрасывать стало бы нечего.
    let since = shared.journal.now();
    let deadline = Instant::now() + PATIENCE;
    while thrown_away(since) == 0 {
        assert!(Instant::now() < deadline, "счётчик ничего не считает");
        stage.wait_for_a_ready_frame();
    }
}

/// Вывод отказывается от кадров окна: меняют его размер. Снятые в это время кадры человек не видел, и съёмке они не достаются. Принял — съёмка
/// берёт то, что попало на экран.
#[test]
fn a_frame_the_output_refused_is_not_spent_on_the_capture() {
    let mut stage = stage(quick(|own| {
        own.captures.after_frames = 2;
        own.captures.longest_side = 64;
        own.captures.points = BTreeSet::from([CapturePoint::Frame]);
    }));
    stage.run("кадр на экране", |app| {
        !app.playback.awaits_frame()
    });
    stage.play();
    let incident = stage.ask();
    // Заказ дошёл до проигрывателя, а нарисованное до него выброшено: дальше каждый новый кадр приходит со снимком.
    stage.bench.window.app().sync_playback_plan();
    stage.wait_for_a_ready_frame();
    let deadline = Instant::now() + PATIENCE;
    let mut refused = 0;
    // Больше, чем просили снять, и ещё один, который мог прийти в окно до заказа.
    while refused < 4 {
        assert!(Instant::now() < deadline, "снятые кадры не пришли");
        thread::sleep(Duration::from_millis(5));
        refused += usize::from(stage.show(Output::Refuses));
    }
    assert!(stage.gpu.memory().used(gpu::Purpose::Capture) > 0);
    let app = stage.bench.window.app();
    assert_eq!(app.black_box.captures().status().taking, 1);
    let witness = app.black_box.witness();
    assert_eq!(
        witness.captured(incident).unwrap().len(),
        0,
        "кадра не видели"
    );
    let seen_before = stage.accepted.len();

    let captured = stage.captured(incident);
    let captured: Vec<_> = captured.iter().map(|own| own.note.frame.clone()).collect();
    let seen = stage.accepted[seen_before..].iter();
    let seen: Vec<_> = seen
        .map(|frame| Some(format!("frame:{}", frame.number())))
        .collect();
    assert_eq!(captured, seen[..2], "сняты первые два, которые приняли");
}

/// Пока никого не снимают, кадры играют и показываются, не взяв ни одного замка съёмки. Считают замки, а не время.
#[test]
fn a_playing_window_takes_no_lock_of_the_capture() {
    let mut stage = stage(quick(|_| {}));
    stage.run("кадр на экране", |app| {
        !app.playback.awaits_frame()
    });
    let captures = stage.bench.window.app().black_box.captures();
    let (locks, seen) = (captures.locks_taken(), stage.accepted.len());
    stage.play();
    let quarter = MediaTime::from_secs_f64(0.25);
    stage.run("игра идёт", move |app| {
        app.playback.position() > quarter
    });
    assert!(stage.accepted.len() > seen, "кадры показаны");
    assert_eq!(captures.locks_taken(), locks);
    // Во время съёмки окно к ней приходит, и счётчик это видит.
    stage.ask();
    stage.show(Output::Accepts);
    assert!(captures.locks_taken() > locks);
}

#[derive(Debug)]
struct Still(Matter);

impl MatterSource for Still {
    fn matter_at(&self, _: Moment<'_>) -> Option<Matter> {
        Some(self.0.clone())
    }
}

/// Кадр, в котором есть всё, что снимают: клип под маской и расчёт физики. Номер клипа — тот, что в проекте.
fn frame_with_everything(captures: &crate::black_box::Captures, clip: u64) -> Arc<FrameSnaps> {
    let gpu = scene::gpu();
    let mask = Mask {
        shape: MaskShape::Ellipse {
            size: [200.0, 200.0],
        },
        operation: MaskOperation::Add,
        anchor: MaskAnchor::Clip,
        center: [0.0, 0.0],
        rotation_degrees: 0.0,
        feather: 0.0,
        expansion: 0.0,
        opacity: 1.0,
        presence: 1.0,
        inverted: false,
    };
    let picture = VisualContent::Media(scene::segment(scene::solid("808080"), 0.0));
    let mut shown = scene::clip(clip, picture, VisualStyle::default());
    shown.masks = vec![mask].into();
    let places: Vec<[f32; 2]> = (0..200).map(|at| [at as f32 - 100.0, 5.0]).collect();
    let basin = ([-400.0, -300.0], [800.0, 600.0], 8.0);
    let flow = MatterFlow::of(&gpu, [&places, &places], basin).unwrap();
    let look = MatterLook {
        texture: MatterTexture::Smooth { foam: 0.0 },
        color: [0.0, 0.0, 1.0, 1.0],
        shine: 0.0,
    };
    let matter = VisualContent::Matter(MatterContent(Arc::new(Still(Matter::Grains {
        flow,
        look,
    }))));
    let water = scene::clip(clip + 1000, matter, VisualStyle::default());
    let montage = scene::timeline(vec![vec![shown], vec![water]]);
    let mut renderer = FrameRenderer::new(gpu, RenderPace::Offline);
    renderer.snap_next(captures.order());
    let size = PixelSize {
        width: 64,
        height: 36,
    };
    let frame = renderer.render(&montage, scene::seconds(1.0), size);
    frame.unwrap().snaps.unwrap()
}

const NAME: &str = "Zebra at the river";

/// Окно, где уже сняли по одному куску каждого вида. Отчёт сохранят в `target`. Третьим — номер клипа [`NAME`].
pub(super) fn with_everything_taken(target: &Path) -> (Bench, Vec<recorder::Captured>, u64) {
    let mut bench = Bench::new(quick(|own| {
        own.captures.after_frames = 1;
        own.captures.points = CapturePoint::ALL.iter().copied().collect();
    }));
    let app = bench.window.app();
    app.replace_document(Project::new(Default::default()), DocumentOrigin::New);
    let seconds = |value| Time::try_from_secs_f64(value).unwrap();
    let range = TimeRange::new(Time::ZERO, seconds(4.0)).unwrap();
    let spec = ClipSpec::text(NAME, "Look", range);
    app.apply_command(EditorCommand::ConnectClip { spec });
    let clip = app.controller.document().tracks()[0].clips()[0]
        .id()
        .value();
    let host = app.controller.host().clone();
    app.black_box.watch_project(&host);
    let picker = super::ReportPicker(target.to_owned());
    app.attach_save_flow(Box::new(AtomicProjectWriter::new()), Box::new(picker));

    let captures = app.black_box.captures();
    captures.window_shows(Shows::TheSame, Screen::Moves);
    let incident = captures.ask(&CaptureWish::default()).unwrap();
    let sound = captures.order().unwrap().sound.clone().unwrap();
    let format = TapeFormat {
        sample_rate: 48_000,
        channels: 2,
    };
    sound.hear(&[0.25; 9600], 1, format, Instant::now());
    let snaps = frame_with_everything(&captures, clip);
    captures.window_shows(Shows::New(Some(snaps)), Screen::Stands);
    assert!(captures.wait_until_done(PATIENCE));
    let captured = app.black_box.witness().captured(incident).unwrap();
    let points: BTreeSet<_> = captured.iter().map(|own| own.note.point).collect();
    assert_eq!(points, CapturePoint::ALL.iter().copied().collect());
    (bench, captured, clip)
}

/// Человек снял кадр, отметил в отчёте всё снятое и сохранил. Клипы в списке названы именем и временем, в самом отчёте имени нет, а
/// проверка читает каждый снимок; испорченный снимок она бракует.
#[test]
fn a_report_with_every_kind_of_capture_is_checked_and_its_clips_are_named() {
    let home = TempDir::new("black-box-captured");
    let target = home.path().join("report");
    let (mut bench, captured, clip) = with_everything_taken(&target);
    bench.open_page();
    bench.window.click("Save report\u{2026}");
    bench.wait_for_words("What goes into the report");
    let named = format!("\u{201c}{NAME}\u{201d} at 00:00:00:00");
    let frame = "\u{b7} frame 00:00:01:00";
    let expected = [
        format!("{named}, just decoded {frame}"),
        format!("{named}, after its effects and color {frame}"),
        format!("Mask of {named} {frame}"),
        format!("Finished frame {frame}"),
    ];
    for label in &expected {
        tick(&mut bench.window, label);
    }
    // У воды в проекте клипа нет, и назвать её нечем: остаётся номер. Расчётов два — до показанного мгновения и после.
    let water = clip + 1000;
    let unnamed = format!("Clip {water}, after its effects and color {frame}");
    tick(&mut bench.window, &unnamed);
    let unnamed = format!("Physics of clip {water} {frame}");
    for number in 0..2 {
        tick_nth(&mut bench.window, &unnamed, number);
    }
    tick(&mut bench.window, "Sound sent to the sound card, 0.1 s");
    reports::save(&mut bench);

    assert_eq!(crate::report_check::verdict(&target, PATIENCE), 0);
    let mut package = Package::open(&Folders, &target).unwrap();
    let taken: Vec<_> = package
        .files()
        .iter()
        .filter(|own| own.capture.is_some())
        .cloned()
        .collect();
    assert_eq!(taken.len(), captured.len());
    for file in &taken {
        let promised = file.capture.as_ref().unwrap().layout.bytes();
        assert_eq!(
            promised,
            Some(package.read(&file.name).unwrap().len() as u64)
        );
    }
    assert!(
        !reports::everything(&target).contains(NAME),
        "имя ушло без спроса"
    );
    let mask = taken
        .iter()
        .find(|own| own.title.starts_with("Mask"))
        .unwrap();
    let path = target.join(&mask.name);
    let mut content = std::fs::read(&path).unwrap();
    content[0] ^= 1;
    std::fs::write(&path, content).unwrap();
    assert_eq!(crate::report_check::verdict(&target, PATIENCE), 1);
}

/// Отмечает строку состава: до неё сначала прокручивают.
fn tick(window: &mut Window, label: &str) {
    tick_nth(window, label, 0);
}

/// То же для одной из строк с одинаковой подписью.
fn tick_nth(window: &mut Window, label: &str, number: usize) {
    fn row<'a>(window: &'a Window, label: &'a str, number: usize) -> egui_kittest::Node<'a> {
        let mut rows = window
            .harness
            .query_all_by_role_and_label(Role::CheckBox, label);
        rows.nth(number)
            .unwrap_or_else(|| panic!("нет строки «{label}»"))
    }
    row(window, label, number).scroll_to_me();
    window.settle();
    row(window, label, number).click();
    window.settle();
    let state = row(window, label, number).accesskit_node().toggled();
    assert_eq!(state, Some(Toggled::True), "{label}");
}
