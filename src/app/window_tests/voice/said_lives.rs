//! Случайные жизни сказанного. Под окном — настоящий движок записи, подставные только звук и беды: молчит диск, молчит устройство, под именем незаконченной записи ложится чужая, у программы
//! отбирают право, окно закрывают посреди речи. Верно всегда одно и то же:
//! 1. каждый отсчёт, сказанный после конца отсчёта, лежит в каком-то файле. Потерять его вправе только человек, который закрыл окно, зная об этом;
//! 2. ответ «вернуть» возвращает ту запись, которую показали, и никакую другую.
//!
//! О зерне и о том, как укорачивают цепочку, — в соседних [`lives`](super::lives).
use super::{
    lives::{Program, number, program, shortest, voice_grants},
    *,
};
use crate::{
    app::{
        Closing,
        close::{CloseState, tests::opened},
        random_edits_tests::{Dice, side_by_side},
        voice_recording::tests::said::Talker,
    },
    session::project::PendingIntent,
    ui::notices,
};
use media_engine::recording::{leave_unfinished, stand::samples_in};
use std::{
    path::{Path, PathBuf},
    thread::JoinHandle,
};

/// Сколько жизней и действий проходят без переменных окружения. Не настройка: это объём самой проверки.
const LIVES: u64 = 24;
const STEPS: usize = 26;

/// Сколько просьб программы могут ждать разом: каждая занимает свою связь, а дверь пускает немногих.
const MOST_ASKING: usize = 3;

/// Запись соседней упавшей программы длится секунду, а чужая, которую подложили под показанное имя, — две: так их и различают.
const NEIGHBOUR_SECONDS: u32 = 1;
const FOREIGN_SECONDS: u32 = 2;

/// Столько кадров ждут вопроса о незаконченных, прежде чем решить, что его не будет.
const SEARCH_FRAMES: usize = 20;

/// Дольше микрофона не ждут: значит, поверх окна вопрос, и записи не будет.
const OPENS_WITHIN: Duration = Duration::from_millis(600);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Act {
    /// Человек: кнопка записи начинает и заканчивает, Escape отменяет отсчёт.
    Record,
    Escape,
    /// Он же говорит, пока его слушают: запись уже идёт, или он её начал и дождался.
    SpeaksUp,
    /// Программа просит записать и остановить.
    Ask,
    Stop,
    RightTaken,
    RightBack,
    /// Говорят столько тысячных секунды.
    Say(usize),
    Frames(usize),
    /// Замолкает весь диск или только папка проекта.
    DiskFallsSilent {
        everywhere: bool,
    },
    DiskAnswers,
    /// Система не открывает устройство или виснет, уже открыв его.
    DeviceFallsSilent {
        half_open: bool,
    },
    DeviceAnswers,
    /// Соседняя программа упала посреди записи, и файл её лежит в той же папке.
    NeighbourDies,
    /// Окно спросило о незаконченных: вернуть их или отложить. А до ответа под тем же именем могла лечь чужая.
    Restore {
        is_swapped: bool,
    },
    Later,
    /// Окно закрывают, а если сразу не вышло — остаются.
    Close,
    /// Проходит столько сотых секунды без единого кадра.
    Waits(u64),
}

fn next(dice: &mut Dice) -> Act {
    match dice.roll(43) {
        0..=3 => Act::Record,
        4 => Act::Escape,
        5..=7 => Act::Ask,
        8 | 9 => Act::Stop,
        10 => dice.pick(&[Act::RightTaken, Act::RightBack, Act::RightBack]),
        11..=18 => Act::Say(dice.pick(&[1, 40, 400, 1500])),
        19..=23 => Act::Frames(dice.pick(&[1, 1, 2, 6])),
        24 | 25 => Act::DiskFallsSilent {
            everywhere: dice.roll(3) == 0,
        },
        26..=28 => Act::DiskAnswers,
        29 => Act::DeviceFallsSilent {
            half_open: dice.roll(2) == 0,
        },
        30 | 31 => Act::DeviceAnswers,
        32 | 33 => Act::Restore {
            is_swapped: dice.roll(2) == 0,
        },
        34 => dice.pick(&[Act::Later, Act::Close]),
        35 | 36 => Act::NeighbourDies,
        37 | 38 => Act::Restore {
            is_swapped: dice.roll(2) == 0,
        },
        _ => Act::Waits(dice.pick(&[2, 10, 60])),
    }
}

const LOST: &str = "сказанное пропало";
const NEVER_ENDS: &str = "беды кончились, а запись нет";
const FOREIGN: &str = "вернули запись, которой не показывали";
const NOT_RESTORED: &str = "показанную запись просили вернуть, а она осталась под рабочим именем";

/// Чем жизнь была полна: пустые жизни ничего не проверяют.
#[derive(Debug, Default, Clone, Copy)]
struct Lived {
    /// Сколько раз сказали то, что обязано остаться.
    spoken: usize,
    /// Сколько раз отвечали «вернуть» о тех, кого показали, и сколько — о подменённых.
    restored: usize,
    swapped: usize,
    /// Сколько файлов подменили.
    moved: usize,
    /// Сколько недописанных записей оставили соседи.
    neighbours: usize,
    /// Закрылось ли окно само.
    closed: usize,
}

struct Room {
    bench: Bench,
    program: Program,
    asking: Vec<JoinHandle<Client>>,
    talker: Talker,
    lived: Lived,
    /// Недописанные записи соседей.
    of_neighbours: Vec<PathBuf>,
    finding: Option<(&'static str, String)>,
    folder: TempDir,
}

impl Room {
    fn new(countdown: u32) -> Self {
        let folder = TempDir::new("said-life");
        let (window, _) = opened(&folder);
        let mut bench = Bench::around(window);
        let app = bench.window.app();
        app.data_folder = Some(folder.file("personal"));
        app.change_settings(|own| own.voice.seen_within_seconds = 30);
        let talker = Talker::at(app, countdown);
        let grants = voice_grants(folder.path(), &[Right::Microphone]);
        let program = program(&mut bench, "Helper", grants);
        Self {
            bench,
            program,
            asking: Vec::new(),
            talker,
            lived: Lived::default(),
            of_neighbours: Vec::new(),
            finding: None,
            folder,
        }
    }

    fn app(&mut self) -> &mut EditorApp {
        self.bench.window.app()
    }

    fn frame(&mut self) {
        self.bench.window.harness.step();
    }

    /// Папка записей проекта и запасная.
    fn folders(&mut self) -> Vec<PathBuf> {
        let folders = self.app().voice_folders().unwrap();
        let both = [Some(folders.usual), folders.rescued];
        both.into_iter().flatten().collect()
    }

    fn report(&mut self, kind: &'static str, told: String) {
        self.finding.get_or_insert((kind, told));
    }

    /// Нажатие одним кадром: очередь стенда нарисовала бы их несколько.
    fn press(&mut self, key: Key) {
        let events = [true, false].map(|pressed| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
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
            self.press(Key::R);
        }
        let until = Instant::now() + OPENS_WITHIN;
        while !self.talker.stand.is_open() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(1));
        }
        self.says(1500);
    }

    fn says(&mut self, samples: usize) {
        let before = self.talker.said.len();
        self.talker.says(samples);
        self.lived.spoken += usize::from(self.talker.said.len() > before);
    }

    /// Чужая запись ложится под показанное имя. Прежнюю уносят рядом: так её возвращают из резервной копии.
    fn swaps_the_shown(&mut self) {
        let shown = self.app().unfinished_voices.shown_files();
        for own in shown.into_iter().filter(|own| own.exists()) {
            self.lived.moved += 1;
            let moved = own.with_file_name(format!("moved {}.wav", self.lived.moved));
            std::fs::rename(&own, moved).unwrap();
            let foreign = leave_unfinished(&own.with_file_name("foreign"), FOREIGN_SECONDS);
            std::fs::rename(foreign, &own).unwrap();
        }
    }

    /// Сколько в проекте подложенных записей.
    fn foreign_in_project(&mut self) -> usize {
        let sources = self.app().document().media_sources().to_vec();
        let files = sources.iter().filter_map(|own| own.asset_path());
        let files = files.map(Path::new).filter(|own| own.exists());
        let is_foreign = |own: &&Path| {
            // Отсчёты здешних записей все разные, а у подложенных один и тот же.
            let samples = samples_in(own);
            let is_even = samples.iter().all(|one| Some(one) == samples.first());
            is_even && samples.len() == FOREIGN_SECONDS as usize * 8000
        };
        files.filter(is_foreign).count()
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

    fn restores(&mut self, is_swapped: bool) {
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
        if is_swapped {
            self.swaps_the_shown();
        }
        if is_swapped {
            self.lived.swapped += 1;
        } else {
            self.lived.restored += 1;
        }
        self.bench.window.click(notices::RESTORE_VOICES);
        let until = Instant::now() + PATIENCE;
        while !self.app().asked_works.is_empty() {
            assert!(Instant::now() < until, "возвращают слишком долго");
            self.frame();
            std::thread::sleep(Duration::from_millis(1));
        }
        let foreign = self.foreign_in_project();
        if is_swapped && foreign > known {
            self.report(
                FOREIGN,
                format!("чужих в проекте {foreign}, а было {known}"),
            );
        }
        // Своя с замолчавшего диска ещё заперта, и вернуть её нельзя, а соседскую не держит никто.
        let is_neighbour = |own: &&PathBuf| self.of_neighbours.contains(own);
        let stays = shown.iter().filter(is_neighbour).find(|own| own.exists());
        if let Some(stays) = stays.filter(|_| !is_swapped).cloned() {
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

    /// Закрывают окно. Зовут человека — он остаётся, а не позвали — окно уходит само.
    fn closes(&mut self) {
        let mut closing = self.app().close_is_asked();
        let until = Instant::now() + PATIENCE;
        while closing == Closing::Underway {
            assert!(
                Instant::now() < until,
                "окно не закрылось и никого не позвало"
            );
            std::thread::sleep(Duration::from_millis(5));
            closing = self.app().follow_closing();
        }
        if closing == Closing::Done {
            return;
        }
        // Вопроса может и не быть: пока его рисуют, ждать становится нечего.
        self.bench.window.settle();
        let stays = match self.app().save.question() {
            Some(PendingIntent::CloseWindow) => "Cancel",
            _ => notices::WORKS_CLOSE_KEEP,
        };
        if self.is_shown(stays) {
            self.bench.window.click(stays);
        }
    }

    fn all_is_kept(&mut self) {
        let folders = self.folders();
        let missing = self.talker.missing(&folders);
        if let (Some(first), Some(last)) = (missing.first(), missing.last()) {
            let told = format!("{} отсчётов, от {first} до {last}", missing.len());
            self.report(LOST, told);
        }
    }

    fn act(&mut self, act: Act) {
        match act {
            Act::Record => self.press(Key::R),
            Act::Escape => self.press(Key::Escape),
            Act::SpeaksUp => self.speaks_up(),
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
            Act::DiskAnswers => self.talker.stand.disk.change(|own| own.hangs = false),
            Act::DeviceFallsSilent { half_open: true } => self.talker.stand.hangs_half_open(true),
            Act::DeviceFallsSilent { half_open: false } => self.talker.stand.falls_silent(true),
            Act::DeviceAnswers => {
                self.talker.stand.falls_silent(false);
                self.talker.stand.hangs_half_open(false);
            }
            Act::NeighbourDies => self.neighbour_dies(),
            Act::Restore { is_swapped } => self.restores(is_swapped),
            Act::Later => {
                if self.is_asked_about_unfinished(notices::COPY_LATER) {
                    self.bench.window.click(notices::COPY_LATER);
                }
            }
            Act::Close => self.closes(),
            Act::Waits(hundredths) => std::thread::sleep(Duration::from_millis(hundredths * 10)),
        }
    }

    /// Кончилась ли жизнь. Закрылось окно — программы больше нет: чего нет на диске, того нет нигде.
    fn is_over(&mut self) -> bool {
        if self.app().close == CloseState::Complete && self.lived.closed == 0 {
            self.lived.closed = 1;
            self.all_is_kept();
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

    /// Беды кончились, запись заканчивают: всё начатое доходит до конца.
    fn settles(&mut self) {
        self.act(Act::DeviceAnswers);
        self.act(Act::DiskAnswers);
        let until = Instant::now() + PATIENCE;
        loop {
            self.frame();
            let app = self.app();
            if app.voice.is_some() {
                app.wind_up_voice_recording();
            }
            let is_quiet = app.voice.is_none() && app.leaving_voices.is_empty();
            if is_quiet && app.asked_voice.is_none() && app.errands.waiting() == 0 {
                break;
            }
            if self.is_over() {
                return;
            }
            if Instant::now() > until {
                let told = self.told_of_voices();
                return self.report(NEVER_ENDS, told);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        self.all_is_kept();
    }
}

struct Life {
    chain: Vec<Act>,
    finding: Option<(&'static str, String)>,
    lived: Lived,
}

fn run(countdown: u32, acts: impl IntoIterator<Item = Act>) -> Life {
    let mut room = Room::new(countdown);
    let mut chain = Vec::new();
    for act in acts {
        room.act(act);
        chain.push(act);
        if room.is_over() {
            break;
        }
    }
    if !room.is_over() {
        room.settles();
    }
    Life {
        chain,
        finding: room.finding.take(),
        lived: room.lived,
    }
}

/// Половина жизней — без отсчёта: там говорят с первого же мига.
const fn countdown(seed: u64) -> u32 {
    (seed % 2) as u32
}

fn live(seed: u64) -> Life {
    let mut dice = Dice::of(seed);
    let mut acts: Vec<Act> = (0..STEPS).map(|_| next(&mut dice)).collect();
    // Половина жизней кончается худшим: посреди речи молчит диск, и окно закрывают.
    if seed % 4 < 2 {
        let everywhere = seed % 8 < 4;
        let silence = Act::DiskFallsSilent { everywhere };
        let healthy = [Act::DeviceAnswers, Act::DiskAnswers, Act::SpeaksUp];
        acts.extend(healthy);
        acts.extend([silence, Act::Say(400), Act::Close]);
    }
    run(countdown(seed), acts)
}

#[test]
fn what_was_said_is_always_in_a_file() {
    let from = number("FASTICREATOR_SAID_FROM").unwrap_or(0);
    let lives = number("FASTICREATOR_SAID_LIVES").unwrap_or(LIVES);
    let seeds: Vec<u64> = (from..from + lives).collect();
    let lived = side_by_side(seeds.clone(), live);
    let mut all = Lived::default();
    let mut told: Vec<(&str, String)> = Vec::new();
    for (seed, life) in seeds.into_iter().zip(lived) {
        all.spoken += life.lived.spoken;
        all.restored += life.lived.restored;
        all.swapped += life.lived.swapped;
        all.moved += life.lived.moved;
        all.neighbours += life.lived.neighbours;
        all.closed += life.lived.closed;
        let Some((kind, words)) = life.finding else {
            continue;
        };
        eprintln!("зерно {seed}: {kind}: {words} {:?}", life.chain);
        // Беду одного рода разбирают один раз.
        if told.iter().any(|(known, _)| *known == kind) {
            continue;
        }
        let (chain, words) = shortest((life.chain, words), |acts| {
            let life = run(countdown(seed), acts);
            let same = life.finding.filter(|(own, _)| *own == kind);
            same.map(|(_, words)| (life.chain, words))
        });
        told.push((
            kind,
            format!("— {kind}: {words} (FASTICREATOR_SAID_FROM={seed} FASTICREATOR_SAID_LIVES=1)\n  действия: {chain:?}"),
        ));
    }
    let told: Vec<String> = told.into_iter().map(|(_, told)| told).collect();
    assert!(told.is_empty(), "{}", told.join("\n"));
    // Зелёный ответ чего-то стоит, только если в жизнях говорили. Одной повторяемой это не должно.
    let is_full = all.spoken > 0 && all.restored > 0 && all.moved > 0 && all.closed > 0;
    assert!(lives < LIVES || is_full, "проверять было нечего: {all:?}");
    eprintln!("{all:?}");
}
