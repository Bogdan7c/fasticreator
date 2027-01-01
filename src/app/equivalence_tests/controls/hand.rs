//! Рука, которая нажимает на каждое управление и смотрит, до чего оно довело.
use super::{
    around,
    screen::{Control, Key as ControlKey, appeared, controls},
    states::{self, State, replace},
};
use crate::{
    app::{editing_tests::Window, reached},
    model::{ids::ClipId, project::Project},
    state::ui_state::UiState,
    test_support::TempDir,
};
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Vec2, accesskit::Role};
use operations::demo::Demo;
use std::{
    collections::{BTreeMap, BTreeSet, HashSet, VecDeque},
    sync::{Arc, Mutex},
    thread::{Builder, Scope, ScopedJoinHandle},
};

/// Глубже меню и списков не бывает: меню, раздел в нём и его строка.
const DEEPEST: usize = 3;
/// Больше управлений ни в одном меню и окошке нет: открылось другое состояние окна, и его обходят отдельно.
const MENU: usize = 120;
/// Дальше по списку не идут: строки там такие же.
const ROWS: usize = 12;
/// В скольких состояниях пробуют управление, пока его обещание никем не доказано.
const TRIES: usize = 8;

/// Об этом окно просит само: у проекта появилась своя папка, и в ней ищут недописанные записи голоса.
const BY_ITSELF: &str = "voice.find_unfinished";

/// Сколько памяти стека у одной руки.
const STACK: usize = 32 << 20;

/// Что вышло.
#[derive(Debug)]
pub(super) struct Pressed {
    pub(super) state: String,
    /// Чем открыли то, где лежит управление.
    pub(super) way: Vec<String>,
    pub(super) control: Control,
    pub(super) reached: BTreeSet<String>,
}

impl Pressed {
    /// Как это управление названо в списке. Строки одного списка — одна ручка: их перечень растёт вместе с форматами и моделями, а смысл у него один.
    fn shown(&self) -> String {
        match self.way.last() {
            Some(list) if list.starts_with("ComboBox") => format!("строка списка {list}"),
            _ => self.control.plain(),
        }
    }

    /// Где оно встретилось: состояние окна и чем открыли то, на чём оно лежит.
    fn met(&self) -> String {
        let way = std::iter::once(self.state.as_str()).chain(self.way.iter().map(String::as_str));
        way.collect::<Vec<_>>().join(" / ")
    }

    /// До чего оно довело, а в имени у него этого нет. Просмотр, который идёт следом за делом или за переходом в другой монтаж, делом не считают.
    pub(super) fn undeclared(&self) -> Vec<&String> {
        let declared = &self.control.deeds;
        let is_deed = |name: &String| !name.starts_with("player.");
        // Просят о просмотре по одному делу за нажатие. Пауза вместе с переходом — это уже следствие: открыли другой монтаж.
        let has_deed = self.reached.len() > 1;
        let reached = self.reached.iter();
        // Настройку владельца программе не сменить. Ошибка — если управление при этом обещает ей `settings.set`; промолчало — всё верно.
        let is_told = |name: &String| *name != reached::OWNER_ONLY || !declared.is_empty();
        let meant = reached.filter(|name| (!has_deed || is_deed(name)) && is_told(name));
        let meant = meant.filter(|name| *name != BY_ITSELF);
        meant.filter(|name| !declared.contains(name)).collect()
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Step {
    control: Control,
    /// Которое из одинаковых.
    nth: usize,
    button: PointerButton,
}

/// Что стало с окном от нажатия.
#[derive(PartialEq)]
enum Outcome {
    Nothing,
    Changed,
    /// Открылось то, на что ещё не нажимали.
    Opened(Step, Vec<Control>),
}

/// Окно в начале пути и то, по чему видно, что оно снова там.
struct Ready {
    window: Window,
    /// Проект, каким его открыли.
    project: Project,
    controls: Vec<Control>,
    memory: egui::Memory,
    state: UiState,
}

/// Нажатие впустую и как до него дойти.
#[derive(Debug)]
struct Empty {
    state: String,
    way: Vec<Step>,
    step: Step,
}

/// Вид, подпись и имя: одинаковые управления рисует одно место кода.
type Kind = (String, Vec<String>);

/// Что узнали все руки вместе.
#[derive(Debug, Default)]
pub(super) struct Found {
    /// Сколько раз на такое нажали.
    known: BTreeMap<Kind, usize>,
    /// До чего довело хоть одно нажатие.
    reached: BTreeSet<String>,
    /// Нажатия, которые обещали имя и ни до чего не довели.
    empty: Vec<Empty>,
    /// Имена, которые видели на управлениях. Нажимают не на все: строки одного длинного списка ведут к одному.
    seen: BTreeSet<String>,
    pub(super) pressed: Vec<Pressed>,
    /// Что видели, но ни в одном состоянии не достали: выключено или закрыто другим.
    pub(super) out_of_reach: BTreeMap<Kind, String>,
}

impl Found {
    fn see(&mut self, shown: &[Control]) {
        let names = shown.iter().flat_map(|own| &own.deeds);
        self.seen.extend(names.cloned());
    }

    /// Имена, которые называют сами управления.
    pub(super) fn promised(&self) -> BTreeSet<String> {
        self.seen.clone()
    }

    /// До чего довели нажатия.
    pub(super) fn reached(&self) -> impl Iterator<Item = String> {
        self.pressed
            .iter()
            .flat_map(|own| own.reached.iter().cloned())
    }

    /// Управления без имени, которые до ядра не довели ни разу, и где одно из таких нашлось.
    pub(super) fn staying(&self) -> BTreeMap<String, String> {
        let silent = self.pressed.iter();
        let silent = silent.filter(|own| own.control.deeds.is_empty() && own.reached.is_empty());
        silent.map(|own| (own.shown(), own.met())).collect()
    }
}

/// Обходит состояния, по потоку на руку, и нажимает в них на всё.
///
/// `proven` — имена, которые уже довели до ядра нажатиями с начала до конца: ради них на одно и то же по многу раз не жмут.
pub(super) fn press_everything(demo: &Demo, hands: usize, proven: BTreeSet<String>) -> Found {
    let files = around::files();
    let states = states::all(demo, &files);
    let found = Mutex::new(Found {
        reached: proven,
        ..Found::default()
    });
    let left = Mutex::new(VecDeque::from_iter(&states));
    std::thread::scope(|scope| {
        let work = || {
            let mut explorer = Explorer::new(demo, &files, &found);
            // Замок отпускают до обхода: иначе работала бы одна рука.
            let next = || left.lock().unwrap().pop_front();
            while let Some(state) = next() {
                let _whose = Whose(&state.name);
                explorer.ready = None;
                explorer.level(state, &[], None);
            }
        };
        let hands: Vec<_> = (0..hands).map(|_| started(scope, work)).collect();
        for hand in hands {
            hand.join().expect("рука обхода");
        }
        started(scope, || try_again(demo, &files, &states, &found));
    });
    let mut found = found.into_inner().unwrap();
    let Found {
        known,
        out_of_reach,
        ..
    } = &mut found;
    out_of_reach.retain(|kind, _| !known.contains_key(kind));
    found
}

/// Поток с запасом стека: окно неоптимизированной сборки рисуется глубоко, а обход ещё и заходит в меню внутри меню.
fn started<'scope>(
    scope: &'scope Scope<'scope, '_>,
    work: impl FnOnce() + Send + 'scope,
) -> ScopedJoinHandle<'scope, ()> {
    let hand = Builder::new()
        .name("рука обхода".to_owned())
        .stack_size(STACK);
    hand.spawn_scoped(scope, work).expect("поток обхода")
}

/// Ещё раз, по одному и в свежем окне, то, что обещало имя и ни до чего не довело: окна обхода торопят друг друга, и меню, закрывшееся раньше срока, не
/// должно сойти за пустое обещание.
fn try_again(demo: &Demo, files: &Arc<TempDir>, states: &[State], found: &Mutex<Found>) {
    let (empty, missing) = {
        let mut found = found.lock().unwrap();
        let missing: Vec<String> = found.seen.difference(&found.reached).cloned().collect();
        (std::mem::take(&mut found.empty), missing)
    };
    for name in missing {
        let same = empty
            .iter()
            .filter(|own| own.step.control.deeds.contains(&name));
        for own in same.take(TRIES) {
            let state = states.iter().find(|state| state.name == own.state);
            let state = state.expect("состояние обхода");
            let mut explorer = Explorer::new(demo, files, found);
            explorer.at(state, &own.way);
            explorer.press(state, &own.way, own.step.clone());
            if found.lock().unwrap().reached.contains(&name) {
                break;
            }
        }
    }
}

/// Говорит, в каком состоянии окна обход упал.
struct Whose<'a>(&'a str);

impl Drop for Whose<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("обход упал здесь: {}", self.0);
        }
    }
}

struct Explorer<'a> {
    demo: &'a Project,
    files: &'a Arc<TempDir>,
    found: &'a Mutex<Found>,
    ready: Option<Ready>,
    /// Сколько нажатий довели до дела.
    deeds: usize,
}

/// Открывает каждое состояние по разу: сломанное видно за секунды, а не посреди обхода.
pub(super) fn open_everything(demo: &Demo) {
    let files = around::files();
    for state in states::all(demo, &files) {
        let mut window = state.open(&demo.project, &files);
        state.enter(&mut window);
        if state.returns() {
            // Второй раз входят в него после каждой правки.
            state.enter(&mut window);
        }
        assert!(!controls(&window).is_empty(), "{}", state.name);
    }
}

impl<'a> Explorer<'a> {
    const fn new(demo: &'a Demo, files: &'a Arc<TempDir>, found: &'a Mutex<Found>) -> Self {
        Self {
            demo: &demo.project,
            files,
            found,
            ready: None,
            deeds: 0,
        }
    }

    /// Нажимает на всё, до чего доходит рука, и заходит в то, что при этом открылось. `only` — в открывшемся нажимают лишь на новое.
    fn level(&mut self, state: &State, way: &[Step], only: Option<&HashSet<ControlKey>>) {
        let here = controls(self.at(state, way));
        self.found.lock().unwrap().see(&here);
        let mut deeper = Vec::new();
        for (index, control) in here.iter().enumerate() {
            if only.is_some_and(|only| !only.contains(&control.key())) {
                continue;
            }
            if !self.is_news(state, way, control) {
                continue;
            }
            let like = here[..index].iter();
            let nth = like.filter(|own| own.key() == control.key()).count();
            let step = |button| Step {
                control: control.clone(),
                nth,
                button,
            };
            // Меню по правой кнопке есть у немногих. Не открылось — окно осталось как было, и возвращать его в начало незачем.
            self.at(state, way);
            let menu = self.press(state, way, step(PointerButton::Secondary));
            if menu != Outcome::Nothing {
                self.at(state, way);
            }
            let opened = self.press(state, way, step(PointerButton::Primary));
            for outcome in [menu, opened] {
                if let Outcome::Opened(step, new) = outcome {
                    deeper.push((step, new));
                }
            }
        }
        for (step, new) in deeper {
            let is_list = step.control.role == Role::ComboBox;
            let way: Vec<Step> = way.iter().cloned().chain([step]).collect();
            if is_list {
                self.list(state, &way, &new);
            } else {
                let keys: HashSet<_> = new.iter().map(Control::key).collect();
                self.level(state, &way, Some(&keys));
            }
        }
    }

    /// Строки списка доводят до одного и того же, поэтому берут их, пока каждое обещанное имя не сбудется: первой стоит выбранная, и от неё ничего не меняется.
    fn list(&mut self, state: &State, way: &[Step], rows: &[Control]) {
        let mut kept: HashSet<&Vec<String>> = HashSet::new();
        for row in rows.iter().take(ROWS) {
            if kept.contains(&row.deeds) {
                continue;
            }
            let before = self.ended_in_a_deed();
            self.level(state, way, Some(&HashSet::from([row.key()])));
            if self.ended_in_a_deed() > before {
                kept.insert(&row.deeds);
            }
        }
    }

    /// Сколько нажатий этой руки уже довели до дела.
    const fn ended_in_a_deed(&self) -> usize {
        self.deeds
    }

    /// Стоит ли нажать: такого ещё не было, или оно обещает то, до чего пока не довело ни одно управление, — в другом состоянии может и довести.
    fn is_news(&self, state: &State, way: &[Step], control: &Control) -> bool {
        // Вкладка инспектора и строка эффекта у каждого клипа открывают своё.
        let is_inspector = control.place.left() > states::INSPECTOR_FROM;
        let whose = if control.deeds.is_empty() && is_inspector {
            state.name.as_str()
        } else {
            ""
        };
        // Строку узнают вместе со списком: «24» среди частот кадров — не та же кнопка, что любое другое число в окне.
        let shown = match way.last() {
            Some(list) if list.control.role == Role::ComboBox => {
                format!("{}: {}", list.control.plain(), control.label)
            }
            _ => control.plain(),
        };
        let kind = (format!("{shown}{whose}"), control.deeds.clone());
        let mut found = self.found.lock().unwrap();
        if !control.is_enabled || !control.is_reachable {
            let seen = found.out_of_reach.entry(kind);
            seen.or_insert_with(|| state.name.clone());
            return false;
        }
        let promises = control.deeds.iter();
        let is_proven = promises.clone().all(|name| found.reached.contains(name));
        let pressed = found.known.entry(kind).or_default();
        let is_wanted = *pressed == 0 || !is_proven && *pressed < TRIES;
        *pressed += usize::from(is_wanted);
        is_wanted
    }

    /// Нажимает в окне, которое уже стоит в конце пути.
    fn press(&mut self, state: &State, way: &[Step], step: Step) -> Outcome {
        let window = &mut self.ready.as_mut().expect("окно в конце пути").window;
        let before = controls(window);
        let Some(control) = same(&before, &step) else {
            return Outcome::Nothing;
        };
        let chosen = chosen_clips(window);
        let reached = press(window, &control, step.button);
        self.deeds += usize::from(!reached.is_empty());
        let after = controls(window);
        let has_changed = after != before;
        let new = appeared(&before, after);
        // Нажатие выделило клип. Что при этом открывается, обходят состояния самих клипов: там и курсор стоит где надо.
        let is_choice = step.button == PointerButton::Primary && chosen_clips(window) != chosen;
        let is_place = is_choice || new.len() > MENU;
        let is_open = reached.is_empty() && !new.is_empty() && !is_place && way.len() < DEEPEST;
        self.found.lock().unwrap().see(&new);
        let outcome = if is_open {
            Outcome::Opened(step.clone(), new)
        } else if has_changed || !reached.is_empty() {
            Outcome::Changed
        } else {
            Outcome::Nothing
        };
        if step.button == PointerButton::Primary || !reached.is_empty() {
            let mut found = self.found.lock().unwrap();
            found.reached.extend(reached.iter().cloned());
            if reached.is_empty() && !control.deeds.is_empty() {
                found.empty.push(Empty {
                    state: state.name.clone(),
                    way: way.to_vec(),
                    step: step.clone(),
                });
            }
            found.pressed.push(Pressed {
                state: state.name.clone(),
                way: way.iter().map(|step| step.control.told()).collect(),
                control,
                reached,
            });
        }
        outcome
    }

    /// Окно в конце пути. Прежнее возвращают в начало, а не вышло — открывают новое.
    fn at(&mut self, state: &State, way: &[Step]) -> &mut Window {
        let (demo, files) = (self.demo, self.files);
        let kept = self.ready.take().and_then(|own| own.back(state));
        let ready = kept.unwrap_or_else(|| {
            let mut window = state.open(demo, files);
            let project = window.app().document().clone();
            state.enter(&mut window);
            unfold(&mut window);
            Ready {
                project,
                controls: controls(&window),
                memory: window.harness.ctx.memory(Clone::clone),
                state: window.app().state.clone(),
                window,
            }
        });
        let window = &mut self.ready.insert(ready).window;
        for step in way {
            let now = controls(window);
            if let Some(found) = same(&now, step) {
                press(window, &found, step.button);
            }
        }
        window
    }
}

impl Ready {
    /// Возвращает окно в начало пути. `None` — нажатие оставило след, который так не убрать.
    fn back(mut self, state: &State) -> Option<Self> {
        // Рука убрана с окна: под мышью у клипов и плиток видно лишнее. Окошко поверх всего закрывают, как закрыл бы человек.
        self.window.harness.event(Event::PointerGone);
        let context = self.window.harness.ctx.clone();
        if context.memory(|memory| memory.top_modal_layer().is_some()) {
            self.window.press(Modifiers::NONE, Key::Escape);
        }
        // Отмена вернула бы монтаж, но не историю: за ней остался бы повтор, и окно было бы уже другим.
        let controller = &self.window.app().controller;
        let has_history = controller.can_undo() || controller.can_redo();
        let is_other = has_history || !controller.document().is_same(&self.project);
        if is_other {
            if !state.returns() {
                return None;
            }
            replace(&mut self.window, &self.project);
        }
        let memory = self.memory.clone();
        self.window.harness.ctx.memory_mut(|own| *own = memory);
        self.window.app().state = self.state.clone();
        if is_other {
            state.enter(&mut self.window);
        } else {
            self.window.settle();
        }
        (controls(&self.window) == self.controls).then_some(self)
    }
}

fn same(now: &[Control], step: &Step) -> Option<Control> {
    let mut like = now.iter().filter(|own| own.key() == step.control.key());
    like.nth(step.nth).cloned()
}

fn chosen_clips(window: &mut Window) -> Vec<ClipId> {
    window.app().state.selection().clips().to_vec()
}

/// Раскрывает свёрнутые разделы, сколько бы их ни вкладывали.
fn unfold(window: &mut Window) {
    for _ in 0..DEEPEST {
        let folded: Vec<Pos2> = controls(window)
            .iter()
            .filter(|own| own.is_folded && own.is_reachable && own.role != Role::ComboBox)
            .map(Control::middle)
            .collect();
        if folded.is_empty() {
            return;
        }
        for at in folded {
            window.click_at(at, PointerButton::Primary, Modifiers::NONE);
        }
    }
}

/// Нажимает так, как это делает рука с управлением такого вида.
fn press(window: &mut Window, control: &Control, button: PointerButton) -> BTreeSet<String> {
    reached::take();
    let middle = control.middle();
    if button == PointerButton::Secondary {
        window.click_at(middle, button, Modifiers::NONE);
        return reached::take();
    }
    match control.role {
        Role::Slider => {
            let size = control.place.size();
            // Ползунок микшера стоит, остальные лежат.
            let by = if size.y > size.x {
                Vec2::new(0.0, -size.y * 0.2)
            } else {
                Vec2::new(size.x * 0.2, 0.0)
            };
            drag(window, middle, by);
        }
        Role::SpinButton => {
            drag(window, middle, Vec2::new(24.0, 0.0));
            // Число уже стояло на краю: его ведут обратно.
            let reached = reached::take();
            if !reached.is_empty() {
                return reached;
            }
            drag(window, middle, Vec2::new(-24.0, 0.0));
        }
        Role::TextInput | Role::MultilineTextInput => {
            window.click_at(middle, button, Modifiers::NONE);
            window.press(Modifiers::CTRL | Modifiers::COMMAND, Key::A);
            window.harness.event(Event::Text("New".to_owned()));
            window.settle();
            window.press(Modifiers::NONE, Key::Enter);
        }
        _ => window.click_at(middle, button, Modifiers::NONE),
    }
    reached::take()
}

fn drag(window: &mut Window, from: Pos2, by: Vec2) {
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    window.harness.event(Event::PointerMoved(from));
    window.harness.step();
    window.harness.event(button(from, true));
    window.harness.step();
    for part in [0.5, 1.0] {
        window.harness.event(Event::PointerMoved(from + by * part));
        window.harness.step();
    }
    window.harness.event(button(from + by, false));
    window.settle();
}
