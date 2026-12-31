//! Кто с кем соперничает за вину. Рядом с бедой всегда идёт что-то ещё, иногда столько же времени, но уверенность отнимает лишь то, что могло
//! вызвать именно её.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{Stand, quiet, stand};
use recorder::{Levels, Story};
use std::time::Duration;
use trace::{EventId, FrameId, Id, JobId, Label, Level, Moment, SubmissionId, Subsystem, Writer};

static ORDERED: Label = Label::new(Subsystem::Playback, Level::Events, "test.ordered");
static DRAW: Label = Label::new(Subsystem::Playback, Level::Telemetry, "test.draw");
static SUBMIT: Label = Label::new(Subsystem::Card, Level::Telemetry, "test.submit");
static QUEUED: Label = Label::new(Subsystem::Card, Level::Telemetry, "test.queued");
static PASS: Label = Label::new(Subsystem::Card, Level::Telemetry, "test.pass");
static WINDOW: Label = Label::new(Subsystem::Playback, Level::Telemetry, "test.window_away");
static THREAD: Label = Label::new(Subsystem::Playback, Level::Telemetry, "test.thread_away");
static BLOCK: Label = Label::new(Subsystem::Sound, Level::Telemetry, "test.block");
static WAIT: Label = Label::new(Subsystem::Card, Level::Telemetry, "test.wait");
static HANDED: Label = Label::new(Subsystem::Playback, Level::Events, "test.handed");
static HARM: Label = Label::new(Subsystem::Playback, Level::Events, "test.harm");

const WINDOW_AWAY: JobId = JobId::new(100);
const THREAD_AWAY: JobId = JobId::new(101);
const SOUND_BLOCK: JobId = JobId::new(102);

/// Кадр, его работа и его отправка под одним числом.
#[derive(Clone, Copy)]
struct Picture(u64);

impl Picture {
    const fn frame(self) -> FrameId {
        FrameId::new(self.0)
    }

    const fn work(self) -> JobId {
        JobId::new(self.0)
    }

    const fn sent(self) -> SubmissionId {
        SubmissionId::new(self.0)
    }
}

const LAST_DRAWN: Picture = Picture(1);
const NEXT: Picture = Picture(2);

/// Сцена, у которой время отрезков назначено в миллисекундах, а связи — как у настоящего проигрывателя.
struct Scene {
    stand: Stand,
    writer: Writer,
    began: Moment,
}

impl Scene {
    fn new() -> Self {
        let mut settings = quiet();
        settings.memory.levels = Levels::everywhere(Level::Telemetry);
        let stand = stand(settings);
        let writer = stand.writer();
        let began = stand.journal.now();
        // Назначенное время уже прошло: будущего в журнале не бывает.
        std::thread::sleep(Duration::from_millis(320));
        Self {
            stand,
            writer,
            began,
        }
    }

    fn at(&self, milliseconds: u64) -> Moment {
        self.began + Duration::from_millis(milliseconds)
    }

    /// Кадр заказали и рисовали на процессоре, потом миллисекунду отдавали видеокарте.
    fn draw(&self, picture: Picture, from: u64, to: u64) {
        let mut ordered = self.writer.event(&ORDERED);
        ordered.about(picture.frame()).at(self.at(from)).send();
        let mut draw = self.writer.event(&DRAW);
        let draw = draw.about(picture.frame()).about(picture.work());
        let draw = draw.caused_by(picture.work());
        draw.span(self.at(from), self.at(to));
        let mut submit = self.writer.event(&SUBMIT);
        let submit = submit.about(picture.sent()).about(picture.work());
        let submit = submit.caused_by(picture.frame());
        submit.span(self.at(to), self.at(to + 1));
    }

    fn pass(&self, picture: Picture, from: u64, to: u64) {
        let mut pass = self.writer.event(&PASS);
        pass.about(picture.sent()).span(self.at(from), self.at(to));
    }

    fn away(&self, label: &'static Label, who: JobId, after: Option<JobId>, during: [u64; 2]) {
        let mut away = self.writer.event(label);
        let away = away.about(who).caused_by(after);
        away.span(self.at(during[0]), self.at(during[1]));
    }

    /// Окно забрало кадр, а перед этим его не было на месте.
    fn hand_late(&self, picture: Picture, at: u64) {
        let mut handed = self.writer.event(&HANDED);
        let handed = handed.about(picture.frame()).caused_by(picture.sent());
        handed.caused_by(WINDOW_AWAY).at(self.at(at)).send();
    }

    /// Запись о вреде: с каким кадром она связана и кого винит сама.
    fn harm(&self, about: Option<Picture>, causes: &[Id], at: u64) -> EventId {
        let mut harm = self.writer.event(&HARM);
        let harm = harm.about(about.map(Picture::frame));
        let harm = harm.caused_by_each(causes.iter().copied());
        harm.at(self.at(at)).send().unwrap()
    }

    fn story(&self) -> Story {
        self.stand.flight.remembered(common::PATIENCE).unwrap()
    }

    /// Кого винят, на сколько миллисекунд и наверняка ли.
    #[track_caller]
    fn verdict(&self, harm: EventId) -> (String, u64, bool) {
        let story = self.story();
        let explanation = story.explain(harm);
        let first = explanation.delays.first().expect("винят кого-то");
        let name = first.entry.name().to_owned();
        (name, first.own_ns / 1_000_000, explanation.is_certain())
    }
}

fn surely(label: &'static Label, milliseconds: u64) -> (String, u64, bool) {
    (label.name().to_owned(), milliseconds, true)
}

/// Поток картинки стоял, и кадры пропали. Окно не приходило столько же, но кадров оно не готовит: опоздал из-за него лишь последний
/// нарисованный. И следующий кадр, как бы долго его ни рисовали, пропавших не держал: за него взялись уже после них.
#[test]
fn frames_that_were_not_drawn_are_not_charged_to_the_window() {
    for (window_from, next_drawn) in [(12, 215), (5, 215), (12, 300)] {
        let scene = Scene::new();
        scene.draw(LAST_DRAWN, 0, 9);
        scene.away(&WINDOW, WINDOW_AWAY, None, [window_from, 208]);
        scene.hand_late(LAST_DRAWN, 208);
        scene.away(&THREAD, THREAD_AWAY, Some(LAST_DRAWN.work()), [10, 210]);
        scene.draw(NEXT, 210, next_drawn);
        let lost = scene.harm(Some(NEXT), &[THREAD_AWAY.into()], next_drawn + 2);
        assert_eq!(scene.verdict(lost), surely(&THREAD, 200));
    }
}

/// Поток стоял не сам по себе: последняя работа ждала видеокарту. Виновата она, и найдена по той же цепочке. А то, что работа делала раньше,
/// к пропаже не относится.
#[test]
fn what_held_the_thread_is_found_behind_it() {
    let scene = Scene::new();
    scene.draw(LAST_DRAWN, 0, 99);
    scene.away(&THREAD, THREAD_AWAY, Some(LAST_DRAWN.work()), [100, 180]);
    let mut wait = scene.writer.event(&WAIT);
    let wait = wait.about(LAST_DRAWN.work()).caused_by(LAST_DRAWN.sent());
    wait.span(scene.at(101), scene.at(179));
    scene.pass(LAST_DRAWN, 100, 178);
    scene.draw(NEXT, 180, 185);
    let lost = scene.harm(Some(NEXT), &[THREAD_AWAY.into()], 187);
    let story = scene.story();
    let explanation = story.explain(lost);
    let own = |label: &'static Label| {
        let own = explanation.time_by(|entry| entry.name() == label.name());
        own.into_iter().find(|(is_own, _)| *is_own).unwrap().1 / 1_000_000
    };
    assert_eq!((own(&PASS), own(&DRAW)), (78, 0));
}

/// Кадры пропали, пока рисовали прошлый. Потом его столько же не забирало окно, но это уже другая беда.
#[test]
fn a_frame_that_was_drawn_for_long_is_not_excused_by_the_window() {
    let scene = Scene::new();
    scene.draw(LAST_DRAWN, 0, 80);
    scene.away(&WINDOW, WINDOW_AWAY, None, [81, 161]);
    scene.hand_late(LAST_DRAWN, 161);
    scene.draw(NEXT, 162, 170);
    let lost = scene.harm(Some(NEXT), &[LAST_DRAWN.frame().into()], 172);
    assert_eq!(scene.verdict(lost), surely(&DRAW, 80));
}

/// Видеокарта дорисовала кадр поздно. Окно в это время не приходило, но рисовать ей не мешало. А до экрана тот же кадр не дошёл вовремя и
/// из-за неё, и из-за окна: здесь причины настоящие обе, и наверняка не скажешь.
#[test]
fn a_late_card_is_not_excused_by_the_window_but_a_late_picture_is_the_fault_of_both() {
    let scene = Scene::new();
    scene.draw(NEXT, 0, 5);
    scene.pass(NEXT, 6, 86);
    scene.away(&WINDOW, WINDOW_AWAY, None, [6, 90]);
    scene.hand_late(NEXT, 90);
    let late = scene.harm(Some(NEXT), &[NEXT.sent().into()], 91);
    assert_eq!(scene.verdict(late), surely(&PASS, 80));
    let drifted = scene.harm(Some(NEXT), &[WINDOW_AWAY.into()], 92);
    let (_, _, is_certain) = scene.verdict(drifted);
    assert!(!is_certain);
}

/// Картинка замерла из-за окна. Перед этим столько же стоял поток картинки: на этот кадр ссылается и та беда, но она своя.
#[test]
fn a_frozen_window_does_not_share_its_guilt_with_the_trouble_before_it() {
    let scene = Scene::new();
    scene.draw(LAST_DRAWN, 0, 9);
    scene.away(&THREAD, THREAD_AWAY, Some(LAST_DRAWN.work()), [10, 90]);
    scene.draw(NEXT, 90, 95);
    scene.harm(Some(NEXT), &[THREAD_AWAY.into()], 97);
    scene.away(&WINDOW, WINDOW_AWAY, None, [100, 180]);
    scene.hand_late(NEXT, 180);
    let stumbled = scene.harm(Some(NEXT), &[WINDOW_AWAY.into()], 181);
    assert_eq!(scene.verdict(stumbled), surely(&WINDOW, 80));
}

/// Карта молчала: кусок звука ждал видеокарту, а та рисовала чужой кадр. Виноват её проход, а не то, что ещё было с тем кадром. Поток
/// звука, которого не было столько же, — причина настоящая: тогда наверняка не скажешь.
#[test]
fn silence_is_not_charged_to_the_life_of_a_strangers_frame() {
    for thread_away in [None, Some([22, 100])] {
        let scene = Scene::new();
        scene.draw(LAST_DRAWN, 0, 99);
        scene.pass(LAST_DRAWN, 100, 180);
        // Первую часть того кадра уже отдали, а остальное ещё готовят.
        let mut rest = scene.writer.event(&DRAW);
        let rest = rest.about(LAST_DRAWN.frame());
        rest.span(scene.at(100), scene.at(182));
        scene.away(&WINDOW, WINDOW_AWAY, None, [100, 181]);
        scene.hand_late(LAST_DRAWN, 181);
        let ours = SubmissionId::new(50);
        let mut queued = scene.writer.event(&QUEUED);
        let queued = queued.about(ours).caused_by(LAST_DRAWN.sent());
        queued.span(scene.at(101), scene.at(180));
        let mut wait = scene.writer.event(&WAIT);
        let wait = wait.about(SOUND_BLOCK).caused_by(ours);
        wait.span(scene.at(101), scene.at(181));
        let mut block = scene.writer.event(&BLOCK);
        let block = block.about(SOUND_BLOCK).caused_by(SOUND_BLOCK);
        let block = block.span(scene.at(100), scene.at(182)).unwrap();
        let mut causes = vec![Id::from(block)];
        if let Some(during) = thread_away {
            scene.away(&THREAD, THREAD_AWAY, None, during);
            causes.push(THREAD_AWAY.into());
        }
        let starved = scene.harm(None, &causes, 183);
        let verdict = scene.verdict(starved);
        match thread_away {
            None => assert_eq!(verdict, surely(&PASS, 80)),
            Some(_) => assert!(!verdict.2, "{verdict:?}"),
        }
    }
}
