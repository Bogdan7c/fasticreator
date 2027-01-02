//! Мир одной жизни: окно с настоящим движком записи, человек и программа перед ним и то, что с ними делают.
use super::{
    super::lives::{Program, program, voice_grants},
    *,
};
use crate::{
    app::{
        Closing,
        asleep::Calls,
        close::{CloseState, tests::opened},
        voice_recording::{VoiceRecording, tests::said::Talker},
    },
    session::project::PendingIntent,
    ui::notices,
};
use gpu::FrameFate;
use law::{Lived, NEVER_ENDS, NOT_LET, NOT_RESTORED, RATE, foreign_among, lost_in};
use media_engine::recording::{RecordingPhase, leave_unfinished, stand::BadDisk, stand::Then};
use std::{
    fs::{File, OpenOptions},
    io::{Seek as _, SeekFrom, Write as _},
    path::{Path, PathBuf},
    thread::JoinHandle,
};

/// Сколько просьб программы могут ждать разом: каждая занимает свою связь, а дверь пускает немногих.
const MOST_ASKING: usize = 3;

/// Запись соседней упавшей программы длиннее первого мегабайта: то, что дальше, обязано быть под присмотром тоже. Чужая — ещё длиннее.
const NEIGHBOUR_SECONDS: u32 = 40;
const FOREIGN_SECONDS: u32 = 41;
/// Таким отсчётом кончается всё, чего человеку не показывали.
pub(super) const FOREIGN_SAMPLE: f32 = 0.5;

/// Столько кадров ждут вопроса о незаконченных, прежде чем решить, что его не будет.
const SEARCH_FRAMES: usize = 20;

/// Дольше микрофона не ждут: значит, поверх окна вопрос, и записи не будет.
const OPENS_WITHIN: Duration = Duration::from_millis(600);

/// Столько здесь ждут молчащее устройство. Дольше этого оно не держит ни сказанного, ни следующей записи.
const DEVICE_ANSWERS_WITHIN: Duration = Duration::from_millis(250);

/// Столько даётся сказанному, чтобы лечь на место, когда диск здоров, а устройство всё ещё молчит.
const WORDS_LAND_WITHIN: Duration = Duration::from_secs(8);

pub(super) struct Room {
    pub(super) bench: Bench,
    /// Чем будят цикл событий, пока окно закрывают без кадров.
    calls: Calls,
    program: Program,
    asking: Vec<JoinHandle<Client>>,
    pub(super) talker: Talker,
    pub(super) film: PathBuf,
    pub(super) lived: Lived,
    /// Недописанные записи соседей.
    of_neighbours: Vec<PathBuf>,
    pub(super) finding: Option<(&'static str, String)>,
    /// С какого мига система держит прежнее устройство, хотя новое открыть даёт.
    stuck_since: Option<Instant>,
    /// Закрыл ли окно человек, а не система.
    pub(super) is_closed_by_person: bool,
    /// Отсчётов, пропавших раньше конца системы: [`Self::lost_before_the_end`].
    pub(super) lost_untold: usize,
    folder: TempDir,
}

impl Room {
    pub(super) fn new(countdown: u32, is_patient: bool) -> Self {
        let folder = TempDir::new("said-life");
        let (window, film, calls) = opened(&folder);
        let mut bench = Bench::around(window);
        let app = bench.window.app();
        app.data_folder = Some(folder.file("personal"));
        app.change_settings(|own| own.voice.seen_within_seconds = 30);
        let mut talker = Talker::at(app, countdown);
        if is_patient {
            talker.stand = StandMicrophone::default();
        }
        talker.stand.waits_for_the_device(DEVICE_ANSWERS_WITHIN);
        app.microphone = Box::new(talker.stand.clone());
        talker.stand.calls(calls.bell());
        let grants = voice_grants(folder.path(), &[Right::Microphone]);
        let program = program(&mut bench, "Helper", grants);
        Self {
            bench,
            calls,
            program,
            asking: Vec::new(),
            talker,
            film,
            lived: Lived::default(),
            of_neighbours: Vec::new(),
            finding: None,
            stuck_since: None,
            is_closed_by_person: true,
            lost_untold: 0,
            folder,
        }
    }

    pub(super) fn app(&mut self) -> &mut EditorApp {
        self.bench.window.app()
    }

    fn frame(&mut self) {
        self.bench.window.harness.step();
    }

    /// Папка записей проекта и запасная.
    pub(super) fn folders(&mut self) -> Vec<PathBuf> {
        let folders = self.app().voice_folders().unwrap();
        let both = [Some(folders.usual), folders.rescued];
        both.into_iter().flatten().collect()
    }

    pub(super) fn report(&mut self, kind: &'static str, told: String) {
        self.finding.get_or_insert((kind, told));
    }

    /// Нажатие одним кадром: очередь стенда нарисовала бы их несколько.
    fn press(&mut self, modifiers: Modifiers, key: Key) {
        let events = [true, false].map(|pressed| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        });
        let input = self.bench.window.harness.input_mut();
        input.events.extend(events);
        self.frame();
    }

    /// Программа просит и ждёт ответа сама по себе. Кадров при этом не рисуют.
    fn send(&mut self, action: &'static str) {
        for asked in std::mem::take(&mut self.asking) {
            if asked.is_finished() {
                self.program.free.push(asked.join().unwrap());
            } else {
                self.asking.push(asked);
            }
        }
        if self.asking.len() == MOST_ASKING {
            return;
        }
        let client = self.program.client(&mut self.bench);
        self.asking.push(std::thread::spawn(move || {
            // Отказ здесь обычное дело: жизнь смотрит на сказанное, а не на ответы.
            let _ = client.act(action, json!({}));
            client
        }));
        // Дошла ли просьба раньше следующего действия, решает случай, и верно обязано быть и так и так.
        std::thread::sleep(Duration::from_millis(3));
    }

    fn speaks_up(&mut self) {
        if self.app().voice.is_none() {
            self.press(Modifiers::NONE, Key::R);
            self.is_let_to_record();
        }
        let until = Instant::now() + OPENS_WITHIN;
        while !self.talker.stand.is_open() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(1));
        }
        self.says(1500);
    }

    /// Прежнее устройство система держит дольше срока, а новое открыть даёт. Не начать запись из-за прежнего окно не вправе.
    fn is_let_to_record(&mut self) {
        let is_overdue = |since: Instant| since.elapsed() > DEVICE_ANSWERS_WITHIN * 2;
        let is_overdue = self.stuck_since.is_some_and(is_overdue);
        let app = self.app();
        let is_refused = app.voice.is_none()
            && app.state.last_notice.as_deref() == Some(notices::MICROPHONE_STILL_CLOSES);
        if is_overdue && is_refused {
            self.report(NOT_LET, "срок давно вышел".to_owned());
        }
    }

    /// Говорят тому, кто слушает: окно показывает запись.
    fn says(&mut self, samples: usize) {
        if self.app().voice.is_none() {
            return;
        }
        let before = self.talker.said.len();
        self.talker.says(samples);
        self.lived.spoken += usize::from(self.talker.said.len() > before);
    }

    fn neighbour_dies(&mut self) {
        self.lived.neighbours += 1;
        let folder = self.folders().remove(0);
        let left = leave_unfinished(&folder.join("neighbour"), NEIGHBOUR_SECONDS);
        // Здесь пишут под номером больше всех прежних, а сосед берёт всё меньшие: имени, под которым пишут, он не займёт.
        let name = format!("Voice {} (unfinished).wav", 900 - self.lived.neighbours);
        let own = folder.join(name);
        std::fs::rename(left, &own).unwrap();
        self.app().offer_what_is_left(std::slice::from_ref(&own));
        self.of_neighbours.push(own);
    }

    /// Подменяет показанные записи, как велено: сразу или в тот самый миг.
    fn swaps(&mut self, how: Swap, shown: &[PathBuf]) {
        for own in shown.iter().filter(|own| own.exists()) {
            self.lived.moved += 1;
            let moved = own.with_file_name(format!("moved {}.wav", self.lived.moved));
            let place = named(own);
            let own = own.clone();
            match how {
                Swap::Nothing => {}
                Swap::Before => puts_foreign(&own, &moved),
                Swap::Rewritten => rewrites_the_end(&own),
                Swap::AtTheLastMoment => {
                    just_before_settling(&place, move || puts_foreign(&own, &moved));
                }
                Swap::OnceRestored => {
                    let own = place.clone();
                    just_before_settling(&place, move || {
                        std::thread::spawn(move || {
                            let until = Instant::now() + PATIENCE;
                            while !own.exists() && Instant::now() < until {
                                std::hint::spin_loop();
                            }
                            // Вернуть могли и отказаться: тогда подменять нечего.
                            if own.exists() {
                                puts_foreign(&own, &moved);
                            }
                        });
                    });
                }
            }
        }
    }

    fn restores(&mut self, swap: Swap) {
        // Ищет их служба, и вопрос появляется не сразу. Говорящего не спрашивают вовсе.
        for _ in 0..SEARCH_FRAMES {
            let app = self.app();
            if app.voice.is_some() || app.unfinished_voices.is_asked() {
                break;
            }
            self.frame();
            std::thread::sleep(Duration::from_millis(5));
        }
        // Вопрос задан, но экран у человека могла забрать другая беда.
        if !self.is_asked_about_unfinished(notices::RESTORE_VOICES) {
            return;
        }
        let known = self.foreign_in_project();
        let shown = self.app().unfinished_voices.shown_files();
        // О подложенной раньше спрашивают заново, как о любой другой: её человек уже видит, и переписать ей конец ещё раз тем же самым — не перемена. А подменили другим файлом — он не видел ни одной.
        let seen = match swap {
            Swap::Nothing | Swap::Rewritten => foreign_among(shown.iter().map(PathBuf::as_path)),
            Swap::Before | Swap::AtTheLastMoment | Swap::OnceRestored => 0,
        };
        let allowed = known + seen;
        self.swaps(swap, &shown);
        if swap == Swap::Nothing {
            self.lived.restored += 1;
        } else {
            self.lived.swapped += 1;
        }
        self.bench.window.click(notices::RESTORE_VOICES);
        let until = Instant::now() + PATIENCE;
        while !self.app().asked_works.is_empty() {
            assert!(Instant::now() < until, "возвращают слишком долго");
            self.frame();
            std::thread::sleep(Duration::from_millis(1));
        }
        self.only_the_shown_is_restored(allowed);
        if swap != Swap::Nothing {
            return;
        }
        // Своя с замолчавшего диска ещё заперта, и вернуть её нельзя, а соседскую не держит никто.
        let is_neighbour = |own: &&PathBuf| self.of_neighbours.contains(own);
        let stays = shown.iter().filter(is_neighbour).find(|own| own.exists());
        if let Some(stays) = stays.cloned() {
            let app = self.app();
            let (is_asked, notice) = (app.unfinished_voices.is_asked(), &app.state.last_notice);
            let told = format!(
                "{} (спрашивают ли ещё: {is_asked}, сказано: {notice:?})",
                stays.display()
            );
            self.report(NOT_RESTORED, told);
        }
    }

    fn is_asked_about_unfinished(&mut self, answer: &str) -> bool {
        self.app().unfinished_voices.is_asked() && {
            self.bench.window.settle();
            self.is_shown(answer)
        }
    }

    fn is_shown(&self, label: &str) -> bool {
        let harness = &self.bench.window.harness;
        harness.query_all_by_label(label).next().is_some()
    }

    /// О чём окно спрашивает, прежде чем закрыться.
    fn question(&mut self) -> Option<Question> {
        if self.app().save.question() == Some(PendingIntent::CloseWindow) {
            Some(Question::Edits)
        } else {
            self.is_shown(notices::WORKS_CLOSE_STOP)
                .then_some(Question::Works)
        }
    }

    fn is_seen(&mut self, is_seen: bool) {
        let fate = match is_seen {
            true => FrameFate::Completed,
            false => FrameFate::Queued,
        };
        self.app().stand_screen.fate = fate;
    }

    fn disk_is(&self, meanwhile: Meanwhile) {
        match meanwhile {
            Meanwhile::Nothing => {}
            Meanwhile::DiskAnswers => answers(&self.talker.stand.disk),
            Meanwhile::DiskRefuses => self.talker.stand.disk.change(|own| {
                own.hangs = false;
                own.bytes_left = Some(0);
                own.then = Then::IsDead;
            }),
        }
    }

    /// Ведёт закрытие, пока без человека не решить или решать уже нечего.
    fn comes_to_a_decision(&mut self, is_drawn: bool) -> Closing {
        if !is_drawn {
            let app = self.bench.window.app();
            let decided = |closing| closing != Closing::Underway;
            return self.calls.close_until(app, decided);
        }
        let until = Instant::now() + PATIENCE;
        loop {
            self.frame();
            if self.app().close == CloseState::Complete {
                return Closing::Done;
            }
            if self.question().is_some() {
                return Closing::PersonDecides;
            }
            let app = self.app();
            if app.close == CloseState::Open && !app.save.is_closing() {
                return Closing::NotAsked;
            }
            assert!(Instant::now() < until, "закрытие стоит: {:?}", app.close);
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn closes(&mut self, how: Leaving) {
        let _ = self.app().close_is_asked();
        self.disk_is(how.meanwhile);
        // Вопросов бывает два: о недописанном и о правках.
        for _ in 0..3 {
            if self.comes_to_a_decision(how.is_drawn) == Closing::Done {
                return;
            }
            // Окно зовёт человека, и его показывают.
            self.is_seen(true);
            // Вопроса может и не быть: пока его рисуют, ждать становится нечего, или остаться решило само окно.
            self.bench.window.settle();
            let Some(question) = self.question() else {
                return;
            };
            let (answer, leaves) = match (how.answer, question) {
                (Answer::Stays | Answer::ChangesMind, Question::Edits) => {
                    (notices::UNSAVED_CANCEL, false)
                }
                (Answer::Saves | Answer::LetsGo, Question::Edits) => (notices::UNSAVED_SAVE, true),
                (Answer::Stays | Answer::Saves, Question::Works) => {
                    (notices::WORKS_CLOSE_KEEP, false)
                }
                (Answer::ChangesMind | Answer::LetsGo, Question::Works) => {
                    self.lets_the_rest_go();
                    (notices::WORKS_CLOSE_STOP, true)
                }
            };
            self.bench.window.click(answer);
            if !leaves {
                // Остался — значит, и терять ничего не согласен.
                self.takes_the_word_back();
                return;
            }
        }
    }

    /// Сколько отсчётов уже пропало, а рассказать об этом окно не успело. Записи тех нет, и спасти их нечем: это тоже названный предел.
    fn lost_before_the_end(&mut self) -> usize {
        let app = self.app();
        let is_over = |own: &&VoiceRecording| {
            let phase = own.phase();
            matches!(
                phase,
                RecordingPhase::Finished(_) | RecordingPhase::Failed(_)
            )
        };
        let lost = app.voices().filter(is_over).map(|own| own.lost().whole());
        let lost: f64 = lost.map(|own| own.as_secs_f64()).sum();
        (lost * RATE).ceil() as usize + lost_in(&app.unseen_voice_words())
    }

    fn system_ends(&mut self, disk_answers_after: Option<u64>) {
        self.is_closed_by_person = false;
        if let Some(hundredths) = disk_answers_after {
            let disk = self.talker.stand.disk.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(hundredths * 10));
                answers(&disk);
            });
        } else if self.talker.stand.disk.trouble().is_bad() {
            // Писать некуда до самого конца: сберечь такое нельзя, и это названный предел.
            self.lets_the_rest_go();
        }
        self.lost_untold = self.lost_before_the_end();
        let _ = self.app().end_by_system();
    }

    pub(super) fn act(&mut self, act: Act) {
        match act {
            Act::Record => self.press(Modifiers::NONE, Key::R),
            Act::Escape => self.press(Modifiers::NONE, Key::Escape),
            Act::SpeaksUp => self.speaks_up(),
            Act::Saves => {
                self.press(Modifiers::COMMAND, Key::S);
                while self.app().save.is_writing() {
                    self.frame();
                }
            }
            Act::Ask => self.send("voice.record"),
            Act::Stop => self.send("voice.stop"),
            Act::RightTaken | Act::RightBack => {
                let more: &[Right] = match act {
                    Act::RightBack => &[Right::Microphone],
                    _ => &[],
                };
                let folder = self.folder.path();
                self.program.set_voice_rights(&mut self.bench, folder, more);
            }
            Act::Say(samples) => self.says(samples),
            Act::Frames(count) => (0..count).for_each(|_| self.frame()),
            Act::DiskFallsSilent { everywhere } => {
                let usual = self.folders().remove(0);
                self.talker.stand.disk.change(|own| {
                    own.hangs = true;
                    own.hangs_in = (!everywhere).then_some(usual);
                });
            }
            Act::DiskRefuses => self.disk_is(Meanwhile::DiskRefuses),
            Act::DiskAnswers => self.disk_is(Meanwhile::DiskAnswers),
            Act::DeviceSulks(how) => {
                self.talker.stand.sulks(how);
                self.stuck_since = None;
            }
            Act::DeviceAnswers => {
                self.talker.stand.sulks(Sulk::Nowhere);
                self.stuck_since = None;
            }
            Act::DeviceAnswersOnlyAnew => {
                self.talker.stand.answers_only_anew();
                self.stuck_since = Some(Instant::now());
            }
            Act::NeighbourDies => self.neighbour_dies(),
            Act::Restore(swap) => self.restores(swap),
            Act::Later => {
                if self.is_asked_about_unfinished(notices::COPY_LATER) {
                    self.bench.window.click(notices::COPY_LATER);
                }
            }
            Act::Close(how) => self.closes(how),
            Act::SystemEnds { disk_answers_after } => self.system_ends(disk_answers_after),
            Act::Hides(is_hidden) => self.is_seen(!is_hidden),
            Act::Waits(hundredths) => std::thread::sleep(Duration::from_millis(hundredths * 10)),
        }
        self.the_sign_is_true();
        self.nothing_is_hidden();
    }

    /// Кончилась ли жизнь. Закрылось окно — программы больше нет: чего нет на диске, того нет нигде.
    pub(super) fn is_over(&mut self) -> bool {
        if self.app().close == CloseState::Complete && self.lived.closed == 0 {
            self.lived.closed = 1;
            self.all_is_kept();
            self.disk_is(Meanwhile::DiskAnswers);
            self.nothing_hides_after_the_goodbye();
        }
        self.finding.is_some() || self.lived.closed > 0
    }

    /// Что ещё не кончилось, словами для разбора.
    fn told_of_voices(&mut self) -> String {
        let app = self.app();
        let voices = app.voice.iter().chain(&app.leaving_voices);
        let voices: Vec<_> = voices
            .map(|own| (own.phase(), own.unsaved(), own.is_microphone_open()))
            .collect();
        let (asked, waiting) = (app.asked_voice.is_some(), app.errands.waiting());
        format!(
            "{voices:?}, просьба {asked}, в очереди {waiting}, закрытие {:?}",
            app.close
        )
    }

    /// Ведёт окно кадрами, пока не станет так. `false` — не дождались, или жизнь кончилась.
    fn steps_until(&mut self, within: Duration, is_so: impl Fn(&EditorApp) -> bool) -> bool {
        let until = Instant::now() + within;
        loop {
            self.frame();
            let app = self.app();
            if app.voice.is_some() {
                app.wind_up_voice_recording();
            }
            if is_so(app) {
                return true;
            }
            if self.is_over() {
                return false;
            }
            if Instant::now() > until {
                let told = self.told_of_voices();
                self.report(NEVER_ENDS, told);
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Беды кончились, запись заканчивают: всё начатое доходит до конца. Сказанное — и тогда, когда устройство так и молчит.
    pub(super) fn settles(&mut self) {
        self.is_seen(true);
        self.act(Act::DiskAnswers);
        let is_landed = self.steps_until(WORDS_LAND_WITHIN, |app| {
            let mut voices = app.voice.iter().chain(&app.leaving_voices);
            voices.all(|own| !own.has_speech() || own.is_kept_for_its_light())
        });
        if !is_landed {
            return;
        }
        self.all_is_kept();
        self.act(Act::DeviceAnswers);
        let is_quiet = self.steps_until(PATIENCE, |app| {
            let is_quiet = app.voice.is_none() && app.leaving_voices.is_empty();
            is_quiet && app.asked_voice.is_none() && app.errands.waiting() == 0
        });
        if is_quiet {
            self.all_is_kept();
        }
    }
}

/// О чём окно спрашивает, закрываясь.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Question {
    Edits,
    Works,
}

/// Диск снова здоров.
fn answers(disk: &BadDisk) {
    disk.change(|own| {
        own.hangs = false;
        own.bytes_left = None;
        own.then = Then::Heals;
    });
}

/// Имя, под которым запись вернут.
fn named(unfinished: &Path) -> PathBuf {
    let name = unfinished.file_name().unwrap().to_string_lossy();
    unfinished.with_file_name(name.replace(" (unfinished)", ""))
}

fn ends_as_foreign(file: &mut File) {
    file.seek(SeekFrom::End(-4)).unwrap();
    file.write_all(&FOREIGN_SAMPLE.to_le_bytes()).unwrap();
}

/// Чужая запись ложится под это имя. Прежнюю уносят рядом: так её возвращают из резервной копии.
fn puts_foreign(own: &Path, moved: &Path) {
    let foreign = leave_unfinished(&moved.with_extension("foreign"), FOREIGN_SECONDS);
    ends_as_foreign(&mut OpenOptions::new().write(true).open(&foreign).unwrap());
    std::fs::rename(own, moved).unwrap();
    std::fs::rename(foreign, own).unwrap();
}

/// Переписывает конец на месте. По длине и времени правки этого не видно.
fn rewrites_the_end(own: &Path) {
    let mut file = OpenOptions::new().write(true).open(own).unwrap();
    let written_at = file.metadata().unwrap().modified().unwrap();
    ends_as_foreign(&mut file);
    file.set_modified(written_at).unwrap();
}
