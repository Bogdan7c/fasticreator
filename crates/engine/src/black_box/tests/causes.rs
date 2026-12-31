//! Чем объясняют беду: соседняя заминка — не причина, ожидание — не отрисовка, а то, что шло одновременно, не складывается.
use super::*;
use crate::black_box::{Cause, FragmentId, Happening, Incident, Opened, Step};
use media_engine::journal as engine;
use recorder::Levels;
use trace::{FrameId, JobId, Level, Moment, PlanId, SubmissionId, Writer};

const LATE_BY: Duration = Duration::from_millis(130);
/// Числа `why` из `docs/core/events.md`.
const WINDOW_AWAY: i64 = 2;
const EDITOR_STOOD: i64 = 5;

/// Чёрный ящик над своим журналом: время отрезков здесь назначают, а не измеряют.
struct Scene {
    black_box: BlackBox,
    writer: Writer,
    journal: Recorder,
}

fn ms(milliseconds: u64) -> Duration {
    Duration::from_millis(milliseconds)
}

impl Scene {
    fn at(level: Level) -> Self {
        let mut settings = settings();
        settings.memory.levels = Levels::everywhere(level);
        // Вторая запись об одной беде приходит после той, что закрепила миг.
        settings.triggers.after = ms(150);
        let journal = Recorder::new(settings.rings()).unwrap();
        Self {
            black_box: BlackBox::on(journal.clone(), settings),
            writer: journal.writer(&WRITER).unwrap(),
            journal,
        }
    }

    fn order(&self, frame: FrameId, plan: PlanId) {
        let mut ordered = self.writer.event(&engine::ORDERED);
        ordered.about(frame).caused_by(plan).send();
    }

    fn late(&self, frame: FrameId) {
        let mut late = self.writer.event(&engine::LATE);
        let late = late.about(frame).value(Value::duration(LATE_BY));
        late.value(Value::duration(Duration::ZERO)).send();
    }

    fn stumbled(&self, frame: FrameId, by: Duration, why: i64) {
        let mut stumbled = self.writer.event(&engine::STUMBLED);
        let stumbled = stumbled.about(frame).value(Value::duration(by));
        stumbled.value(Value::code(why)).send();
    }

    /// Отрезок, который начался через `from` после `began` и длился до `to`.
    fn span(&self, label: &'static Label, about: FrameId, (from, to): (u64, u64), began: Moment) {
        let mut span = self.writer.event(label);
        span.about(about).span(began + ms(from), began + ms(to));
    }

    /// Миг, после которого прошло двести миллисекунд: будущего в журнале не бывает.
    fn past(&self) -> Moment {
        let began = self.journal.now();
        thread::sleep(ms(200));
        began
    }

    /// Происшествие, когда его рассказ разобран.
    fn told(&mut self) -> Incident {
        let deadline = Instant::now() + PATIENCE;
        loop {
            let status = self.black_box.status().unwrap();
            let incidents = self.black_box.incidents(&status);
            self.black_box.poll();
            let is_told = |own: &&Incident| own.cause != Cause::NotSought;
            if let Some(told) = incidents.iter().find(is_told) {
                return told.clone();
            }
            assert!(Instant::now() < deadline, "{incidents:?}");
            thread::sleep(ms(5));
        }
    }

    /// На что ушло время по рассказу для человека.
    fn delays(&mut self, incident: FragmentId) -> Vec<(Step, Duration)> {
        self.black_box.open_incident(incident);
        let deadline = Instant::now() + PATIENCE;
        loop {
            self.black_box.poll();
            if let Some((_, Opened::Told(journey))) = self.black_box.opened() {
                return journey.delays.clone();
            }
            assert!(Instant::now() < deadline);
            thread::sleep(ms(5));
        }
    }
}

const fn surely(step: Step) -> Cause {
    let is_certain = true;
    Cause::Step { step, is_certain }
}

/// Рядом случилась чужая заминка: другой кадр другого плана. Её причиной эту беду не объясняют. Заминка того же кадра — объясняет, хотя
/// записана позже.
#[test]
fn a_neighbouring_stumble_does_not_explain_someone_elses_frame() {
    let (ours, strangers) = (FrameId::new(7), FrameId::new(8));
    let mut scene = Scene::at(Level::Events);
    scene.order(ours, PlanId::new(1));
    scene.order(strangers, PlanId::new(2));
    scene.late(ours);
    scene.stumbled(strangers, ms(400), EDITOR_STOOD);
    let told = scene.told();
    assert_eq!(told.happening, Happening::LateFrame { by: Some(LATE_BY) });
    assert_eq!(told.cause, Cause::NeedsTimings);

    let mut scene = Scene::at(Level::Events);
    scene.late(ours);
    scene.stumbled(strangers, ms(400), EDITOR_STOOD);
    scene.stumbled(ours, ms(300), WINDOW_AWAY);
    let told = scene.told();
    assert_eq!(told.happening, Happening::Stumble { by: Some(ms(300)) });
    assert_eq!(told.cause, surely(Step::WindowAway));
}

/// Кадры разные, но одного плана и рядом: похоже на одну заморозку, а доказать нечем. Беду называют своим именем, причину —
/// предположительно.
#[test]
fn a_stumble_of_the_same_plan_is_only_a_guess() {
    let (ours, next) = (FrameId::new(7), FrameId::new(9));
    let mut scene = Scene::at(Level::Events);
    scene.order(ours, PlanId::new(1));
    scene.order(next, PlanId::new(1));
    scene.late(ours);
    scene.stumbled(next, ms(400), EDITOR_STOOD);
    let told = scene.told();
    assert_eq!(told.happening, Happening::LateFrame { by: Some(LATE_BY) });
    let guess = Cause::Step {
        step: Step::EditorStood,
        is_certain: false,
    };
    assert_eq!(told.cause, guess);
}

/// Процессор стоял у драйвера, а отметок видеокарты об этой работе нет: это ожидание, и рисовала ли она долго, неизвестно. С её отметками
/// виновата она.
#[test]
fn waiting_for_the_driver_is_not_called_drawing() {
    let frame = FrameId::new(7);
    for (label, is_measured, expected) in [
        (&gpu::journal::WAIT, false, Step::DriverWait),
        (&gpu::journal::SUBMIT, false, Step::DriverWait),
        (&gpu::journal::READ_MARKS, false, Step::DriverWait),
        (&gpu::journal::WAIT, true, Step::Drawing),
    ] {
        let mut scene = Scene::at(Level::Telemetry);
        let work = SubmissionId::new(3);
        let began = scene.past();
        let mut wait = scene.writer.event(label);
        let wait = wait.about(frame).caused_by(work);
        wait.span(began, began + ms(120));
        if is_measured {
            let mut pass = scene.writer.event(&gpu::journal::PASS);
            pass.about(work).span(began + ms(1), began + ms(119));
        }
        scene.late(frame);
        let told = scene.told();
        let Cause::Step { step, .. } = told.cause else {
            panic!("{}: {told:?}", label.name());
        };
        assert_eq!(step, expected, "{}", label.name());
    }
}

/// Два файла читали одновременно по 60 мс. Чтение заняло 60 мс, а не 120, и дольше него была работа процессора в 80. Одинаковые шаги
/// подряд складываются по-прежнему.
#[test]
fn what_went_at_once_is_not_added_up() {
    let frame = FrameId::new(7);
    let mut scene = Scene::at(Level::Telemetry);
    let began = scene.past();
    scene.span(&engine::READ, frame, (0, 60), began);
    scene.span(&engine::READ, frame, (0, 60), began);
    scene.span(&engine::PREPARE, frame, (100, 180), began);
    scene.late(frame);
    let told = scene.told();
    assert_eq!(told.cause, surely(Step::Processor));
    let delays = scene.delays(told.id);
    assert_eq!(
        delays,
        [(Step::Processor, ms(80)), (Step::ReadingFile, ms(60))]
    );

    // Четыре чтения по 25 мс подряд держали кадр дольше, чем одна работа в 40, хотя каждое короче неё.
    let mut scene = Scene::at(Level::Telemetry);
    let began = scene.past();
    for turn in 0..4 {
        let from = turn * 30;
        scene.span(&engine::READ, frame, (from, from + 25), began);
    }
    scene.span(&engine::PREPARE, frame, (120, 160), began);
    scene.late(frame);
    let told = scene.told();
    assert_eq!(told.cause, surely(Step::ReadingFile));
    let delays = scene.delays(told.id);
    assert_eq!(
        delays,
        [(Step::ReadingFile, ms(100)), (Step::Processor, ms(40))]
    );
}

/// Подготовка кадра шла 80 мс, и чтение двумя кусками — столько же или почти столько. Виноват кто-то из двоих, и наверняка не скажешь.
#[test]
fn an_equal_share_of_two_steps_is_only_a_guess() {
    let frame = FrameId::new(7);
    for piece in [40, 37, 43] {
        let mut scene = Scene::at(Level::Telemetry);
        let began = scene.past();
        scene.span(&engine::PREPARE, frame, (0, 80), began);
        scene.span(&engine::READ, frame, (80, 80 + piece), began);
        let second = (80 + piece, 80 + 2 * piece);
        scene.span(&engine::READ, frame, second, began);
        scene.late(frame);
        let told = scene.told();
        let Cause::Step { is_certain, .. } = told.cause else {
            panic!("{told:?}");
        };
        assert!(!is_certain, "чтение по {piece} мс: {told:?}");
    }
}

/// Видеокарта рисовала кадр 120 мс, и почти столько же за ним не приходило окно. Рисовать оно не мешало, поэтому в опоздании видеокарты виновата
/// она одна. А от звука картинка отстала из-за обеих, и наверняка не скажешь.
#[test]
fn an_absent_window_is_no_excuse_for_a_late_card() {
    let (frame, work, away) = (FrameId::new(7), SubmissionId::new(3), JobId::new(5));
    for is_card_late in [true, false] {
        let mut scene = Scene::at(Level::Telemetry);
        let began = scene.past();
        scene.span(&engine::PREPARE, frame, (0, 5), began);
        let mut submit = scene.writer.event(&gpu::journal::SUBMIT);
        let submit = submit.about(work).caused_by(frame);
        submit.span(began + ms(5), began + ms(6));
        let mut pass = scene.writer.event(&gpu::journal::PASS);
        pass.about(work).span(began + ms(6), began + ms(126));
        let mut window = scene.writer.event(&engine::WINDOW_AWAY);
        window.about(away).span(began + ms(7), began + ms(130));
        let mut handed = scene.writer.event(&engine::HANDED);
        handed.about(frame).caused_by(work).caused_by(away).send();
        let harm = if is_card_late {
            &engine::LATE
        } else {
            &engine::DRIFT
        };
        let mut harm = scene.writer.event(harm);
        let harm = harm.about(frame).value(Value::duration(LATE_BY));
        if is_card_late {
            let harm = harm.caused_by(work);
            harm.value(Value::duration(Duration::ZERO)).send();
        } else {
            harm.caused_by(away).send();
        }
        let told = scene.told();
        let delays = scene.delays(told.id);
        let is_window_named = delays.iter().any(|(step, _)| *step == Step::WindowAway);
        assert_eq!(is_window_named, !is_card_late, "{delays:?}");
        if is_card_late {
            assert_eq!(told.cause, surely(Step::Drawing));
        } else {
            let guess = Cause::Step {
                step: Step::WindowAway,
                is_certain: false,
            };
            assert_eq!(told.cause, guess);
        }
    }
}
