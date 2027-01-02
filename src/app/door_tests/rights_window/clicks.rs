//! Закон щелчков по карточке: после каждого щелчка показанное, действующее и «всё выданное минус всё отнятое, по порядку
//! щелчков» — одно и то же. Щелчки настоящие, по странице. Часть записей не удаётся, а часть вторых щелчков делают раньше,
//! чем записан первый. Чего ждут, эта проверка считает сама: из названий кнопок и их порядка.
use super::*;
use std::{
    collections::BTreeSet,
    fs::{File, Permissions},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

/// Жизни постоянны: проверка не мигает.
const LIVES: u64 = 16;
const STEPS: usize = 7;
const FOLDERS: [&str; 3] = ["a", "b", "c"];

#[derive(Debug, Clone, Copy, PartialEq)]
enum Click {
    Step(Level),
    Export(Decision),
    Shelves(bool),
    AddFolder(usize),
    RemoveFolder(usize),
    Power(bool),
    NewSecret,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Pace {
    /// Щёлкнули и дождались записи.
    Calm,
    /// Папка списка не пишется.
    Failing,
    /// Два щелчка, пока список занят: второй сделан раньше, чем записан первый.
    Twice,
}

/// Что программе можно.
#[derive(Debug, Clone, PartialEq)]
struct Allowed {
    folders: BTreeSet<usize>,
    level: Level,
    export: Decision,
    shelves: bool,
    is_on: bool,
}

impl Allowed {
    /// Что станет записано после щелчка — словами карточки.
    fn after(&self, click: Click) -> Self {
        let mut next = self.clone();
        match click {
            // Ступень заменяет строки под собой; прямое «нет» выводу видео снимает только его переключатель.
            Click::Step(level) => {
                next.level = level;
                if next.export != Decision::Deny {
                    next.export = Decision::Ask;
                }
                next.shelves = false;
            }
            Click::Export(decision) => next.export = decision,
            Click::Shelves(is_on) => next.shelves = is_on,
            Click::AddFolder(folder) => {
                next.folders.insert(folder);
            }
            Click::RemoveFolder(folder) => {
                next.folders.remove(&folder);
            }
            Click::Power(is_on) => next.is_on = is_on,
            Click::NewSecret => {}
        }
        next
    }
}

fn rank(decision: Decision) -> u8 {
    match decision {
        Decision::Deny => 0,
        Decision::Ask => 1,
        Decision::Allow => 2,
    }
}

/// Выданное (записанное) и отнятое поверх него щелчками, запись которых не удалась.
#[derive(Debug, Clone)]
struct Model {
    record: Allowed,
    gone: BTreeSet<usize>,
    level: Level,
    export: Decision,
    shelves: bool,
    is_on: bool,
    is_secret_gone: bool,
}

impl Model {
    fn new(record: Allowed) -> Self {
        Self {
            record,
            gone: BTreeSet::new(),
            level: Level::Edit,
            export: Decision::Allow,
            shelves: true,
            is_on: true,
            is_secret_gone: false,
        }
    }

    fn clicked(&mut self, click: Click, is_written: bool) {
        let next = self.record.after(click);
        if is_written {
            // Удачная запись решает свой предмет заново.
            match click {
                Click::Step(_) => self.level = Level::Edit,
                Click::Export(_) => self.export = Decision::Allow,
                Click::Shelves(_) => self.shelves = true,
                Click::AddFolder(folder) | Click::RemoveFolder(folder) => {
                    self.gone.remove(&folder);
                }
                Click::Power(_) => self.is_on = true,
                Click::NewSecret => self.is_secret_gone = false,
            }
            self.record = next;
            return;
        }
        let was = &self.record;
        self.gone.extend(was.folders.difference(&next.folders));
        if next.level < was.level {
            self.level = self.level.min(next.level);
        }
        if rank(next.export) < rank(was.export) && rank(next.export) < rank(self.export) {
            self.export = next.export;
        }
        self.shelves &= !was.shelves || next.shelves;
        self.is_on &= !was.is_on || next.is_on;
        self.is_secret_gone |= click == Click::NewSecret;
    }

    fn effective(&self) -> Allowed {
        let record = &self.record;
        Allowed {
            folders: record.folders.difference(&self.gone).copied().collect(),
            level: record.level.min(self.level),
            export: match rank(record.export) < rank(self.export) {
                true => record.export,
                false => self.export,
            },
            shelves: record.shelves && self.shelves,
            is_on: record.is_on && self.is_on,
        }
    }
}

/// Права, какими их называют строки ядра и карточки.
#[derive(Debug, PartialEq)]
struct Answered {
    reads: BTreeSet<String>,
    writes: BTreeSet<String>,
    edits: Decision,
    export: Decision,
    shelves: Decision,
}

fn answered(grants: &[Grant]) -> Answered {
    let folders = |right| {
        let open = grants
            .iter()
            .filter(|own| own.right == right && own.decision != Decision::Deny);
        open.flat_map(|own| own.scope.folders.clone()).collect()
    };
    let first = |right| {
        let own = grants.iter().find(|own| own.right == right);
        own.map_or(Decision::Deny, |own| own.decision)
    };
    Answered {
        reads: folders(Right::ReadFiles),
        writes: folders(Right::WriteFiles),
        edits: first(Right::EditDirectly),
        export: first(Right::Export),
        shelves: first(Right::ChangeShelves),
    }
}

struct Dice(u64);

impl Dice {
    fn below(&mut self, count: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % count as u64).unwrap()
    }
}

struct Card {
    /// Здесь настройки окна и список коннекторов.
    home: TempDir,
    bench: Bench,
    connector: ConnectorId,
    secret: String,
    folders: [PathBuf; 3],
    model: Model,
}

impl Card {
    fn new() -> Self {
        let home = TempDir::new("door-clicks");
        let file = home.file("workspace.toml");
        std::fs::write(&file, "version = 2\n").unwrap();
        let mut bench = Bench::around(Window::with_settings(SettingsHome::at(file)));
        let folders = FOLDERS.map(|name| {
            let folder = home.file(name);
            std::fs::create_dir(&folder).unwrap();
            folder
        });
        let access = Access {
            folders: folders[..2].iter().map(|own| shown_path(own)).collect(),
            ..Access::usual(Level::Edit)
        };
        let (connector, secret) = bench.connector("Helper", access.grants_with([]));
        let connector = ConnectorId::new(connector).unwrap();
        open_page(&mut bench.window);
        press(&mut bench.window, "Change…");
        let model = Model::new(Allowed {
            folders: [0, 1].into(),
            level: Level::Edit,
            export: Decision::Ask,
            shelves: false,
            is_on: true,
        });
        Self {
            home,
            bench,
            connector,
            secret,
            folders,
            model,
        }
    }

    fn window(&mut self) -> &mut Window {
        &mut self.bench.window
    }

    /// Щелчки, которые карточка сейчас предлагает и которые что-то меняют.
    fn offered(&mut self) -> Vec<Click> {
        let view = view(self.window());
        let mut clicks = vec![Click::Power(!view.connector.is_on), Click::NewSecret];
        let chosen = view.access.as_ref().map(|access| access.level);
        for level in [Level::Suggest, Level::Edit] {
            if chosen != Some(level) {
                clicks.push(Click::Step(level));
            }
        }
        // Вывод и заготовки карточка показывает, только пока ступень узнаётся.
        if let Some(access) = view.access.filter(|own| own.level > Level::NoAccess) {
            let others = [Decision::Deny, Decision::Ask, Decision::Allow];
            let others = others.into_iter().filter(|own| *own != access.export);
            clicks.extend(others.map(Click::Export));
            clicks.push(Click::Shelves(!access.shelves.is_yes()));
        }
        for (at, folder) in self.folders.iter().enumerate() {
            let listed = view.connector.folders.contains(&shown_path(folder));
            clicks.push(match listed {
                true => Click::RemoveFolder(at),
                false => Click::AddFolder(at),
            });
        }
        clicks
    }

    /// Щёлкает и не ждёт, чем кончится запись.
    fn click(&mut self, click: Click) {
        let connector = self.connector.clone();
        match click {
            Click::Step(level) => self.press(|window| node(window, level.title())),
            Click::Export(decision) => {
                let label = match decision {
                    Decision::Deny => "No",
                    Decision::Ask => "Ask me",
                    Decision::Allow => "Yes",
                };
                self.press(|window| node(window, label));
            }
            Click::Shelves(_) => self.press(|window| {
                let mut named = window.harness.get_all_by_label(words::CHANGE_SHELVES);
                let knob = named.find(|node| node.accesskit_node().role() != Role::Label);
                let knob = knob.expect("тумблер");
                knob.scroll_to_me();
                knob.rect()
            }),
            Click::AddFolder(folder) => {
                let folder = self.folders[folder].clone();
                self.window().app().open_folder_to(&connector, &folder);
                self.window().harness.step();
            }
            Click::RemoveFolder(folder) => {
                let folder = shown_path(&self.folders[folder]);
                self.press(|window| {
                    let line = node(window, &folder).center().y;
                    let mut buttons = window.harness.get_all_by_label("Remove");
                    let button = buttons.find(|own| (own.rect().center().y - line).abs() < 12.0);
                    button.expect("кнопка у папки").rect()
                });
            }
            Click::Power(is_on) => {
                let label = if is_on { "Turn on" } else { "Turn off" };
                self.press(|window| node(window, label));
            }
            Click::NewSecret => self.press(|window| node(window, "New secret")),
        }
    }

    /// Щелчок без ожидания двери: [`Window::click_at`] прежде дорисовывает прошлое и ждёт, пока всё прошенное запишут.
    fn press(&mut self, find: impl Fn(&Window) -> egui::Rect) {
        let window = self.window();
        let (mut before, mut stood) = (f32::INFINITY, 0);
        // Прокрутка плавная и начинается не в тот же кадр: ждут, пока узел не простоит несколько подряд.
        for _ in 0..60 {
            let now = find(window).center().y;
            window.harness.step();
            stood = match (now - before).abs() < 0.5 {
                true => stood + 1,
                false => 0,
            };
            before = now;
            if stood == 3 {
                break;
            }
        }
        let place = find(window).center();
        window.harness.event(egui::Event::PointerMoved(place));
        window.harness.step();
        for pressed in [true, false] {
            window.harness.event(egui::Event::PointerButton {
                pos: place,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
            window.harness.step();
        }
        window.harness.step();
    }

    /// Файл этого имени где-то среди настроек окна.
    fn list_folder(&self) -> PathBuf {
        fn find(folder: &Path) -> Option<PathBuf> {
            for entry in std::fs::read_dir(folder).ok()?.flatten() {
                let path = entry.path();
                if path
                    .file_name()
                    .is_some_and(|name| name == "connectors.json")
                {
                    return Some(folder.to_path_buf());
                }
                if let Some(found) = path.is_dir().then(|| find(&path)).flatten() {
                    return Some(found);
                }
            }
            None
        }
        let folder = self.home.file("workspace.toml");
        find(folder.parent().unwrap()).expect("список коннекторов")
    }

    /// Секрет, который показала страница, дальше и есть секрет программы.
    fn takes_the_secret(&mut self) {
        if let Some(new) = self.window().app().state.settings.connections.secret.take() {
            self.secret = new.secret.reveal().to_owned();
            self.window().settle();
        }
    }

    /// Чем показанное и действующее расходятся с ожидаемым.
    fn differs(&mut self) -> Option<String> {
        let expected = self.model.effective();
        let folders: BTreeSet<String> = expected
            .folders
            .iter()
            .map(|at| shown_path(&self.folders[*at]))
            .collect();
        let rights = Answered {
            reads: folders.clone(),
            writes: folders.clone(),
            edits: match expected.level {
                Level::Edit => Decision::Allow,
                _ => Decision::Ask,
            },
            export: expected.export,
            shelves: match expected.shelves {
                true => Decision::Allow,
                false => Decision::Deny,
            },
        };
        let connector = self.connector.to_string();
        let entrance = Entrance::knock(&connector, &self.secret).unwrap();
        let settings = Settings {
            answer_within: PATIENCE,
            reconnect_for: PATIENCE,
            retry_for: Duration::ZERO,
            ..Settings::named("Probe").unwrap()
        };
        let client = Client::connect(Local::at(self.bench.address()), entrance, settings);
        let is_let_in = expected.is_on && !self.model.is_secret_gone;
        match client {
            Ok(client) if is_let_in => {
                let given = answered(&client.welcome().grants);
                if given != rights {
                    return Some(format!("действует {given:?}, а ждали {rights:?}"));
                }
            }
            Ok(_) => return Some("пустили того, кого пускать нельзя".to_owned()),
            Err(error) if is_let_in => return Some(format!("не пустили: {error}")),
            Err(_) => {}
        }
        let view = view(self.window());
        if view.connector.is_on != expected.is_on {
            return Some(format!("на карточке включён: {}", view.connector.is_on));
        }
        if !expected.is_on {
            return None;
        }
        let rows = view.rulings.iter().flat_map(|ruling| ruling.grants.clone());
        let told = answered(&rows.collect::<Vec<_>>());
        if told != rights {
            return Some(format!("показано {told:?}, а ждали {rights:?}"));
        }
        // Строка папки без пометки «убрана» — открытая папка. Длинный путь переносит пометку на следующую строчку, поэтому
        // она принадлежит ближайшему пути не ниже себя.
        let window = &self.bench.window;
        let line_of = |label: &str| {
            let mut rows = window.harness.query_all_by_label(label);
            rows.next().map(|row| row.rect().center().y)
        };
        let rows: Vec<(String, f32)> = self
            .folders
            .iter()
            .filter_map(|folder| {
                let label = shown_path(folder);
                line_of(&label).map(|line| (label, line))
            })
            .collect();
        let marked: BTreeSet<&str> = window
            .harness
            .query_all_by_label_contains("Removed")
            .filter_map(|mark| {
                let line = mark.rect().center().y;
                let above = rows.iter().filter(|row| row.1 <= line + 6.0);
                let nearest = above.max_by(|one, other| one.1.total_cmp(&other.1));
                nearest.map(|row| row.0.as_str())
            })
            .collect();
        let open = rows.iter().map(|row| row.0.clone());
        let open: BTreeSet<String> = open.filter(|row| !marked.contains(row.as_str())).collect();
        (open != folders).then(|| format!("строки папок {open:?}, а открыты {folders:?}"))
    }
}

fn shown_path(folder: &Path) -> String {
    folder.display().to_string()
}

fn node(window: &Window, label: &str) -> egui::Rect {
    let node = window.harness.get_by_label(label);
    node.scroll_to_me();
    node.rect()
}

/// Одна жизнь карточки: щелчки подряд, после каждого шага — сверка. Возвращает первое расхождение с рассказом.
fn life(seed: u64, paces: &[Pace]) -> Option<String> {
    let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut card = Card::new();
    let mut history = Vec::new();
    for _ in 0..STEPS {
        let pace = paces[dice.below(paces.len())];
        let offered = card.offered();
        let click = offered[dice.below(offered.len())];
        history.push((pace, click));
        match pace {
            Pace::Calm => {
                card.click(click);
                card.window().settle();
                card.model.clicked(click, true);
            }
            Pace::Failing => {
                let folder = card.list_folder();
                std::fs::set_permissions(&folder, Permissions::from_mode(0o500)).unwrap();
                card.click(click);
                card.window().settle();
                std::fs::set_permissions(&folder, Permissions::from_mode(0o700)).unwrap();
                card.model.clicked(click, false);
            }
            Pace::Twice => {
                let lock = card.list_folder().join("connectors.lock");
                let lock = File::options().write(true).open(lock).unwrap();
                lock.lock().unwrap();
                card.click(click);
                let offered = card.offered();
                let second = offered[dice.below(offered.len())];
                history.push((pace, second));
                card.click(second);
                drop(lock);
                card.window().settle();
                card.model.clicked(click, true);
                card.model.clicked(second, true);
            }
        }
        card.takes_the_secret();
        card.window().settle();
        if let Some(why) = card.differs() {
            return Some(format!("жизнь {seed}: {why}\n{history:?}"));
        }
    }
    None
}

fn judge(paces: &[Pace]) {
    let broken: Vec<String> = (1..=LIVES).filter_map(|seed| life(seed, paces)).collect();
    let shortest = broken.iter().min_by_key(|story| story.len());
    assert!(
        broken.is_empty(),
        "разошлись {} жизней из {LIVES}, короче всех:\n{}",
        broken.len(),
        shortest.map_or("", String::as_str)
    );
}

/// Все записи удаются, но щелчки идут по два подряд, пока первый ещё пишется.
#[test]
fn a_second_click_does_not_bring_back_what_the_first_took() {
    judge(&[Pace::Twice, Pace::Twice, Pace::Calm]);
}

/// Часть записей не удаётся, а за ними щёлкают дальше: отнимают, возвращают, повторяют.
#[test]
fn a_failed_write_holds_only_what_it_took() {
    judge(&[
        Pace::Failing,
        Pace::Failing,
        Pace::Calm,
        Pace::Calm,
        Pace::Twice,
    ]);
}
