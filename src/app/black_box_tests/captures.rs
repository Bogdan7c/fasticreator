//! Глубокий захват в живом окне: кадры настоящего проигрывателя сняты изнутри, когда их уже отдали на экран.
use super::*;
use crate::black_box::CaptureWish;
use recorder::{CaptureLayout, CapturePoint, FragmentId};
use std::collections::BTreeSet;

/// Окно с настоящим проигрывателем и четырьмя секундами фигуры на экране.
struct Stage {
    bench: Bench,
    gpu: Gpu,
}

fn stage(settings: BlackBoxSettings) -> Stage {
    let mut bench = Bench::new(settings);
    let gpu = media_engine::test_support::own_gpu();
    let playback = EnginePlayback::new(gpu.clone(), Arc::new(|| {})).unwrap();
    let app = bench.window.app();
    app.playback.use_device(Box::new(playback));
    app.replace_document(Project::new(Default::default()), DocumentOrigin::New);
    let length = Time::try_from_secs_f64(4.0).unwrap();
    let range = TimeRange::new(Time::ZERO, length).unwrap();
    let spec = ClipSpec::shape(Shape::new(ShapeKind::Rectangle), range);
    app.apply_command(EditorCommand::ConnectClip { spec });
    Stage { bench, gpu }
}

impl Stage {
    /// Шаги окна вместе с показом: метку кадра забирают, как это делает настоящее окно.
    fn run(&mut self, what: &str, ready: impl Fn(&mut EditorApp) -> bool) {
        let deadline = Instant::now() + PATIENCE;
        while !ready(self.bench.window.app()) {
            assert!(Instant::now() < deadline, "не дождались: {what}");
            thread::sleep(Duration::from_millis(5));
            self.bench.window.harness.step();
            self.bench.window.app().take_frame_to_carry();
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

/// На паузе просьба перерисовывает показанный кадр и снимает его: ждать, пока человек сдвинет плейхед, не нужно.
#[test]
fn a_request_takes_the_still_frame_on_screen() {
    let mut stage = stage(quick(|own| {
        own.captures.after_frames = 1;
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
    let toggle = crate::state::player::TransportAction::TogglePlayback;
    stage.bench.window.app().route_playback_transport(toggle);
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
