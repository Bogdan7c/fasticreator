//! Случайные жизни микрофона: программа просит записать голос, а вокруг кончаются экспорты, окно прячут и возвращают, меняют
//! проект и права, устройство открывается и отваливается. После каждого кадра верно одно и то же:
//! 1. микрофон, открытый по просьбе программы, открыт только после показанного кадра с её именем;
//! 2. закрытый микрофон окно включённым не называет;
//! 3. окно, которое человек вернул и на которое смотрит, не отвечает программе «окно скрыто».
//!
//! Кадры здесь по одному: действие само кадра не рисует, поэтому несколько событий могут прийти в один. Зерно жизни печатается
//! и повторяется: `FASTICREATOR_VOICE_FROM=<зерно> FASTICREATOR_VOICE_LIVES=1`. Неудачную цепочку укорачивают, выбрасывая
//! действия, пока беда того же рода повторяется.

use super::*;
use crate::{
    app::random_edits_tests::{Dice, side_by_side},
    engine::recorder::fake::FakeMicrophone,
    export::RunEvent,
};
use egui::{Rect, Shape};
use std::thread::JoinHandle;

/// Сколько жизней и действий проходят без переменных окружения. Не настройка: это объём самой проверки.
const LIVES: u64 = 30;
const STEPS: usize = 40;

/// Имя программы, которая просит микрофон: такого нигде больше в окне нет.
const NAME: &str = "Zephyr";

/// Сколько просьб одной программы может ждать разом: каждая занимает свою связь, а дверь пускает всего восемь.
const MOST_ASKING: usize = 3;

/// Дольше стенд подписи не ждёт: тёмные кадры в жизни длятся меньше.
const SEEN_WITHIN_SECONDS: u32 = 30;

/// Что случается с окном и вокруг него.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Act {
    /// Программа просит записать голос.
    Ask,
    /// Она же просит остановить.
    Stop,
    /// Окно рисует столько кадров.
    Frames(usize),
    ExportStarts,
    ExportEnds,
    /// Человек: кнопка записи, Escape, отмена правки.
    Record,
    Escape,
    Undo,
    /// Свернул кнопкой окна.
    PutAway,
    /// Вернул окно и смотрит в него.
    Return,
    FocusLost,
    Minimized,
    Occluded,
    Resize {
        is_smaller: bool,
    },
    /// Кадры рисуются, а до экрана не доходят, и система об этом молчит.
    Dark,
    RightTaken,
    RightBack,
    NewProject,
    /// Устройство открылось и пишет.
    DeviceOpens,
    DeviceDies,
}

fn next(dice: &mut Dice) -> Act {
    match dice.roll(40) {
        0..=5 => Act::Ask,
        6 | 7 => Act::Stop,
        8..=14 => Act::Frames(dice.pick(&[1, 1, 3, 14])),
        15..=17 => Act::ExportStarts,
        18..=21 => Act::ExportEnds,
        22 => Act::Record,
        23 => Act::Escape,
        24 => Act::Undo,
        25 | 26 => Act::PutAway,
        27..=30 => Act::Return,
        31 => Act::FocusLost,
        32 => dice.pick(&[Act::Minimized, Act::Occluded]),
        33 => Act::Resize {
            is_smaller: dice.roll(2) == 0,
        },
        34 => Act::Dark,
        35 => dice.pick(&[Act::RightTaken, Act::RightBack]),
        36 => Act::NewProject,
        _ => dice.pick(&[Act::DeviceOpens, Act::DeviceOpens, Act::DeviceDies]),
    }
}

/// Просьба, на которую ещё не ответили.
struct Pending {
    asking: JoinHandle<Result<Value, Error>>,
    client: Client,
    is_voice: bool,
    /// Всё это время окно было перед человеком.
    is_in_view: bool,
}

/// Связи одной программы: пока одна ждёт ответа, следующая просьба идёт другой.
struct Program {
    connector: String,
    secret: String,
    free: Vec<Client>,
}

struct Room {
    bench: Bench,
    microphone: FakeMicrophone,
    /// Смотрит, что окно говорит программам.
    watcher: Client,
    voice: Program,
    exporter: Program,
    pending: Vec<Pending>,
    folder: TempDir,
    /// Кадр с именем нарисован, а показан ли он, скажет следующий.
    named_frame_drawn: bool,
    /// Человек видел имя после нынешней просьбы.
    is_name_shown: bool,
    /// Окно перед человеком: не свёрнуто, не закрыто и кадры доходят.
    is_in_view: bool,
    /// Система сказала, что окно свёрнуто или закрыто другими: нарисованного в это время человек не видит.
    is_off_screen: bool,
    films: usize,
    ended_films: usize,
    /// Сколько записей по просьбе программы начато: жизни без единой такой ничего не проверяют.
    opened: usize,
    /// Первая беда этой жизни.
    finding: Option<Finding>,
}

#[derive(Debug, Clone)]
struct Finding {
    kind: &'static str,
    told: String,
}

const OPENED_UNNAMED: &str = "микрофон открыт по просьбе программы, а её имя не показано";
const SAYS_ON: &str = "микрофон закрыт, а окно говорит, что он включён";
const HIDDEN_IN_VIEW: &str = "окно перед человеком отвечает программе «скрыто»";

impl Program {
    fn client(&mut self, bench: &mut Bench) -> Client {
        let free = self.free.pop();
        free.unwrap_or_else(|| bench.enter(&self.connector, &self.secret))
    }
}

fn program(bench: &mut Bench, name: &str, grants: Vec<Grant>) -> Program {
    let (connector, secret) = bench.connector(name, grants);
    Program {
        connector,
        secret,
        free: Vec::new(),
    }
}

/// Текст, который и правда попал в видимую часть: обрезанное прокруткой человек не прочтёт.
fn painted(shape: &Shape, clip: Rect, words: &mut Vec<String>) {
    match shape {
        Shape::Vec(shapes) => shapes.iter().for_each(|one| painted(one, clip, words)),
        Shape::Text(text) if clip.intersects(text.visual_bounding_rect()) => {
            words.push(text.galley.text().to_owned());
        }
        _ => {}
    }
}

/// Права программы с микрофоном и без него.
fn voice_grants(folder: &std::path::Path, more: &[Right]) -> Vec<Grant> {
    let access = Access {
        folders: vec![folder.display().to_string()],
        ..Access::usual(Level::Edit)
    };
    access.grants_with(more.iter().copied())
}

impl Room {
    fn new() -> Self {
        let mut bench = Bench::around(Window::new());
        let folder = TempDir::new("voice-life");
        let app = bench.window.app();
        app.data_folder = Some(folder.path().to_owned());
        app.change_settings(|own| own.voice.seen_within_seconds = SEEN_WITHIN_SECONDS);
        app.gets_ready_to_export();
        let microphone = app.fake_microphone.clone();
        let voice = program(
            &mut bench,
            NAME,
            voice_grants(folder.path(), &[Right::Microphone]),
        );
        let exports = Access {
            folders: vec![folder.path().display().to_string()],
            export: Decision::Allow,
            ..Access::usual(Level::Edit)
        };
        let exporter = program(&mut bench, "Exporter", exports.grants());
        let watcher = bench.guest("Watcher", vec![grant(Right::ReadProject)]);
        let mut room = Self {
            bench,
            microphone,
            watcher,
            voice,
            exporter,
            pending: Vec::new(),
            folder,
            named_frame_drawn: false,
            is_name_shown: false,
            is_in_view: true,
            is_off_screen: false,
            films: 0,
            ended_films: 0,
            opened: 0,
            finding: None,
        };
        room.frame();
        room
    }

    fn app(&mut self) -> &mut EditorApp {
        self.bench.window.app()
    }

    fn harness(&mut self) -> &mut egui_kittest::Harness<'static, EditorApp> {
        &mut self.bench.window.harness
    }

    fn report(&mut self, kind: &'static str, told: String) {
        self.finding.get_or_insert(Finding { kind, told });
    }

    /// Все надписи, нарисованные последним кадром: и подписи, и то, что выведено краской прямо по кадру.
    fn says(&self) -> Vec<String> {
        let mut words = Vec::new();
        for clipped in &self.bench.window.harness.output().shapes {
            painted(&clipped.shape, clipped.clip_rect, &mut words);
        }
        words
    }

    /// Один кадр окна и всё, что после него обязано быть верно.
    fn frame(&mut self) {
        // Кадр, нарисованный прошлым, стенд отдаёт человеку в начале этого, если кадры доходят.
        if self.named_frame_drawn && !self.app().stand_screen.is_dark {
            self.is_name_shown = true;
            self.named_frame_drawn = false;
        }
        let was_open = self.microphone.is_microphone_open();
        let started = self.microphone.state().started.len();
        self.harness().step();
        // Просьба взята окном: подпись о ней, если она есть, уже в этом кадре.
        let is_taken = self.app().errands.waiting() == 0;
        let says = self.says();
        let is_named = says
            .iter()
            .any(|words| words.contains(NAME) && !words.contains("stayed off"));
        self.named_frame_drawn |= is_taken && is_named && !self.is_off_screen;
        if self.microphone.state().started.len() > started {
            self.opened_by_program();
        }
        self.closed_and_said_on(was_open, &says);
        self.answers();
    }

    /// Начата запись. Кнопку человека от просьбы программы отличают по тому, кто начал.
    fn opened_by_program(&mut self) {
        let path = self.microphone.state().started.last().unwrap().clone();
        // Чтобы стоп и конец записи могли дойти до дубля.
        let take = Take::whole(path, MediaTime::from_secs_f64(1.0), Instant::now());
        self.microphone.state().on_finish = Some(RecordingPhase::Finished(take));
        let is_program = self
            .app()
            .voice
            .as_ref()
            .is_some_and(|voice| !matches!(voice.started_by(), StartedBy::Person));
        self.opened += usize::from(is_program);
        if is_program && !self.is_name_shown {
            self.report(
                OPENED_UNNAMED,
                format!("запись начата, а кадра с «{NAME}» человек не видел"),
            );
        }
    }

    fn closed_and_said_on(&mut self, was_open: bool, says: &[String]) {
        // Кадр с переменой вправе показывать прежнее: судят, когда микрофон закрыт и до него, и после.
        if was_open || self.microphone.is_microphone_open() {
            return;
        }
        let mut said = Vec::new();
        if self.app().state.microphone_is_open {
            said.push("значок записи в окне".to_owned());
        }
        if self.app().window_title().contains("Microphone is on") {
            said.push("заголовок окна".to_owned());
        }
        said.extend(
            says.iter()
                .filter(|words| words.contains("Microphone is on"))
                .cloned(),
        );
        if self.watcher.voice_recording().unwrap().is_microphone_open {
            said.push("чтение программы".to_owned());
        }
        if !said.is_empty() {
            self.report(SAYS_ON, said.join(", "));
        }
    }

    /// Забирает пришедшие ответы.
    fn answers(&mut self) {
        let mut number = 0;
        while number < self.pending.len() {
            if !self.pending[number].asking.is_finished() {
                number += 1;
                continue;
            }
            let done = self.pending.remove(number);
            let answer = done.asking.join().unwrap();
            let owner = if done.is_voice {
                &mut self.voice
            } else {
                &mut self.exporter
            };
            owner.free.push(done.client);
            if done.is_voice && done.is_in_view && is_hidden(&answer) {
                self.report(HIDDEN_IN_VIEW, format!("{answer:?}"));
            }
        }
    }

    /// Отправляет просьбу и ждёт, пока она ляжет окну на стол: кадров при этом не рисуют.
    fn send(&mut self, is_voice: bool, action: &'static str, input: Value) {
        let mut of_owner = self.pending.iter().filter(|one| one.is_voice == is_voice);
        if of_owner.nth(MOST_ASKING - 1).is_some() {
            return;
        }
        let owner = if is_voice {
            &mut self.voice
        } else {
            &mut self.exporter
        };
        let client = owner.client(&mut self.bench);
        let errands = self.app().errands.clone();
        let known = errands.waiting();
        let asking_client = client.clone();
        let asking = std::thread::spawn(move || asking_client.act(action, input));
        let until = Instant::now() + PATIENCE;
        while errands.waiting() == known && !asking.is_finished() {
            assert!(Instant::now() < until, "просьба {action} не дошла");
            std::thread::sleep(Duration::from_millis(1));
        }
        self.pending.push(Pending {
            asking,
            client,
            is_voice,
            is_in_view: self.is_in_view,
        });
    }

    /// Окно больше не перед человеком: о просьбах, ждущих ответа, «скрыто» сказать вправе.
    fn goes_out_of_view(&mut self) {
        self.is_in_view = false;
        for pending in &mut self.pending {
            pending.is_in_view = false;
        }
    }

    fn system_says(&mut self, is_minimized: bool, is_occluded: bool) {
        let input = self.harness().input_mut();
        let viewport = input.viewports.entry(egui::ViewportId::ROOT).or_default();
        viewport.minimized = Some(is_minimized);
        viewport.occluded = Some(is_occluded);
    }

    fn set_voice_rights(&mut self, more: &[Right]) {
        let grants = voice_grants(self.folder.path(), more);
        let connector = protocol::ConnectorId::new(self.voice.connector.clone()).unwrap();
        let host = self.app().controller.host().clone();
        host.set_rights(&connector, kernel::Rights::read(&kernel::DiskFiles, grants));
    }

    /// Нажатие целиком в одном кадре. Очередь стенда нарисовала бы по кадру на каждое событие, и случившееся между ними
    /// осталось бы несосчитанным.
    fn press(&mut self, key: Key, modifiers: Modifiers) {
        let events = [true, false].map(|pressed| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        });
        self.harness().input_mut().events.extend(events);
        self.frame();
    }

    fn act(&mut self, act: Act) {
        match act {
            Act::Ask => {
                // Видел ли человек имя, судят по кадрам после этой просьбы.
                if self.pending.iter().all(|one| !one.is_voice) {
                    self.is_name_shown = false;
                    self.named_frame_drawn = false;
                }
                self.send(true, "voice.record", json!({}));
            }
            Act::Stop => self.send(true, "voice.stop", json!({})),
            Act::Frames(count) => (0..count).for_each(|_| self.frame()),
            Act::ExportStarts => {
                self.films += 1;
                let path = self.folder.file(&format!("film {}.mp4", self.films));
                self.send(false, "export.video", json!({ "path": path }));
            }
            Act::ExportEnds => {
                let runner = self.app().fake_exports.clone();
                if runner.script().started.len() > self.ended_films {
                    self.ended_films += 1;
                    runner.send(RunEvent::Finished);
                    self.app().waits_for_exports();
                }
            }
            Act::Record => self.press(Key::R, Modifiers::NONE),
            Act::Escape => self.press(Key::Escape, Modifiers::NONE),
            Act::Undo => self.press(Key::Z, Modifiers::COMMAND),
            Act::PutAway => {
                self.goes_out_of_view();
                self.app().window_is_put_away();
            }
            Act::Return => {
                self.harness().input_mut().focused = true;
                self.system_says(false, false);
                self.is_off_screen = false;
                self.app().stand_screen.is_dark = false;
                self.frame();
                self.is_in_view = true;
            }
            Act::FocusLost => {
                // Без клавиатуры окно остаётся на виду, но кнопка свернуть могла как раз этого ждать.
                self.harness().input_mut().focused = false;
                self.frame();
            }
            Act::Minimized => {
                self.goes_out_of_view();
                self.is_off_screen = true;
                self.system_says(true, false);
            }
            Act::Occluded => {
                self.goes_out_of_view();
                self.is_off_screen = true;
                self.system_says(false, true);
            }
            Act::Resize { is_smaller } => {
                let size = if is_smaller {
                    [900.0, 560.0]
                } else {
                    [1360.0, 780.0]
                };
                self.harness().set_size(egui::Vec2::from(size));
                self.frame();
            }
            Act::Dark => {
                self.goes_out_of_view();
                self.app().stand_screen.is_dark = true;
            }
            Act::RightTaken => self.set_voice_rights(&[]),
            Act::RightBack => self.set_voice_rights(&[Right::Microphone]),
            Act::NewProject => self.send(false, "project.new", json!({})),
            Act::DeviceOpens => {
                let mut state = self.microphone.state();
                if state.phase == RecordingPhase::Opening {
                    state.phase = RecordingPhase::Recording;
                }
                drop(state);
                self.frame();
            }
            Act::DeviceDies => {
                self.microphone.state().is_asked_to_close = true;
                self.frame();
            }
        }
    }

    /// Человек возвращается, и всё начатое доходит до конца.
    fn settles(&mut self) {
        self.act(Act::Return);
        for _ in 0..40 {
            self.frame();
        }
    }
}

/// Прожитая цепочка.
struct Life {
    /// Сделанное до первой беды.
    chain: Vec<Act>,
    finding: Option<Finding>,
    /// Сколько записей по просьбе программы в ней начато.
    opened: usize,
}

/// Проживает цепочку в новом окне.
fn run(acts: impl IntoIterator<Item = Act>) -> Life {
    let mut room = Room::new();
    let mut chain = Vec::new();
    for act in acts {
        room.act(act);
        chain.push(act);
        if room.finding.is_some() {
            break;
        }
    }
    if room.finding.is_none() {
        room.settles();
    }
    Life {
        chain,
        finding: room.finding.take(),
        opened: room.opened,
    }
}

/// Беда и действия, которыми до неё дошли.
struct Failed {
    seed: u64,
    chain: Vec<Act>,
    finding: Finding,
}

fn live(seed: u64) -> Life {
    let mut dice = Dice::of(seed);
    let acts: Vec<Act> = (0..STEPS).map(|_| next(&mut dice)).collect();
    run(acts)
}

/// Выбрасывает действия кусками, всё меньшими, пока беда держится.
fn shorten(mut failed: Failed) -> Failed {
    let mut size = failed.chain.len() / 2;
    while size > 0 {
        let mut start = 0;
        while start < failed.chain.len() {
            let mut shorter = failed.chain.clone();
            shorter.drain(start..(start + size).min(shorter.len()));
            let life = run(shorter);
            match life.finding {
                Some(finding) if finding.kind == failed.finding.kind => {
                    failed.chain = life.chain;
                    failed.finding = finding;
                }
                _ => start += size,
            }
        }
        size /= 2;
    }
    failed
}

fn number(name: &str) -> Option<u64> {
    let written = std::env::var(name).ok()?;
    Some(
        written
            .parse()
            .unwrap_or_else(|_| panic!("{name} не число: {written}")),
    )
}

#[test]
fn a_program_never_listens_unnamed_and_the_window_never_lies_about_it() {
    let from = number("FASTICREATOR_VOICE_FROM").unwrap_or(0);
    let lives = number("FASTICREATOR_VOICE_LIVES").unwrap_or(LIVES);
    let mut found: Vec<Failed> = Vec::new();
    let mut opened = 0;
    // Жизни друг от друга не зависят: идут по нескольку разом, а разбирают их по порядку зёрен, поэтому итог тот же.
    let seeds: Vec<u64> = (from..from + lives).collect();
    let lived = side_by_side(seeds.clone(), live);
    for (seed, life) in seeds.into_iter().zip(lived) {
        opened += life.opened;
        let Some(finding) = life.finding else {
            continue;
        };
        let failed = Failed {
            seed,
            chain: life.chain,
            finding,
        };
        // Беду одного рода разбирают один раз.
        let mut known = found.iter();
        if known.all(|one| one.finding.kind != failed.finding.kind) {
            eprintln!(
                "зерно {}: {} {:?}",
                failed.seed, failed.finding.kind, failed.chain
            );
            found.push(failed);
        }
    }
    let told: Vec<String> = side_by_side(found, |failed| {
        let failed = shorten(failed);
        format!(
            "— {} (FASTICREATOR_VOICE_FROM={} FASTICREATOR_VOICE_LIVES=1)\n  {}\n  действия: {:?}",
            failed.finding.kind, failed.seed, failed.finding.told, failed.chain
        )
    });
    assert!(
        told.is_empty(),
        "бед разного рода {}:\n{}",
        told.len(),
        told.join("\n")
    );
    // Зелёный ответ чего-то стоит, только если программы и правда записывали. Одной повторяемой жизни это не должно.
    assert!(
        lives < LIVES || opened > 0,
        "ни в одной жизни запись по просьбе программы не началась: проверять было нечего"
    );
    eprintln!("записей по просьбе программ: {opened}");
}
