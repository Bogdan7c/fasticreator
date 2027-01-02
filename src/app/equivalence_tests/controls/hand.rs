//! Рука, которая нажимает на каждое управление и смотрит, до чего оно довело.
use super::{
    again, around,
    found::{Empty, Found, Kind, Place, Pressed, Rank, Unpressed},
    proof::{Before, Proof},
    rounds,
    screen::{Control, Key as ControlKey, appeared, bring, controls},
    states::{self, State, replace},
};
use crate::{
    app::editing_tests::Window,
    model::{ids::ClipId, project::Project},
    state::ui_state::UiState,
    test_support::TempDir,
    workspace::settings::WorkspaceSettings,
};
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Vec2, accesskit::Role};
use operations::demo::Demo;
use std::{
    collections::{BTreeSet, HashSet},
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, Mutex},
    thread::{Builder, Scope, ScopedJoinHandle},
};

/// Глубже меню и списков не бывает: меню, раздел в нём и его строка.
const DEEPEST: usize = 3;
/// Больше управлений ни в одном меню и окошке нет: открылось другое состояние окна, и его обходят отдельно.
const MENU: usize = 120;
/// Дальше по списку не идут: строки там такие же.
const ROWS: usize = 12;

/// Поиск предмета, вокруг которого рука рисует рамку, и размер этой рамки.
const OUTLINED: &str = "tracking.object.search";
const OUTLINE: Vec2 = Vec2::new(80.0, 40.0);

/// Сколько памяти стека у одной руки.
const STACK: usize = 32 << 20;

#[derive(Clone, Debug)]
pub(super) struct Step {
    pub(super) control: Control,
    /// Которое из одинаковых.
    pub(super) nth: usize,
    pub(super) button: PointerButton,
    pub(super) place: Place,
}

impl Step {
    pub(super) fn is_list(&self) -> bool {
        self.control.role == Role::ComboBox
    }
}

/// Стоит ли нажимать.
enum News {
    Press(Place),
    /// Здесь уже не станут, но место запомнят.
    Later(Place),
    Nothing,
}

/// Что стало с окном от нажатия.
enum Outcome {
    Nothing,
    Changed,
    /// Открылось то, на что ещё не нажимали.
    Opened(Box<Opened>),
}

/// Меню, список или окошко, которое открыло нажатие.
struct Opened {
    by: Step,
    new: Vec<Control>,
    places: Vec<Place>,
}

/// Что предстоит обойти: состояние окна или открытое в нём.
struct Job<'a> {
    state: &'a State,
    way: Vec<Step>,
    /// Нажимают только на это. `None` — на всё, что видно.
    new: Option<Vec<Control>>,
    /// Каким запишут то, что здесь видно: по этому делят работу.
    places: Vec<Place>,
}

/// Окно в начале пути и то, по чему видно, что оно снова там.
struct Ready {
    window: Window,
    /// Проект, каким его открыли.
    project: Project,
    controls: Vec<Control>,
    memory: egui::Memory,
    state: UiState,
    /// Большинство настроек на экране не видно: переключённая в меню всплыла бы потом на чужой странице.
    settings: Arc<WorkspaceSettings>,
}

/// Образец, его файлы и все состояния окна, в которых его обходят.
pub(super) struct Ground {
    demo: Demo,
    files: Arc<TempDir>,
    states: Vec<State>,
}

impl<'a> Job<'a> {
    /// Состояние целиком, пока в нём ни на что не нажали.
    const fn of(state: &'a State, places: Vec<Place>) -> Self {
        Self {
            state,
            way: Vec::new(),
            new: None,
            places,
        }
    }
}

impl Ground {
    pub(super) fn state(&self, name: &str) -> &State {
        let own = self.states.iter().find(|state| state.name == name);
        own.expect("состояние обхода")
    }

    pub(super) fn states(&self) -> &[State] {
        &self.states
    }

    pub(super) fn new() -> Self {
        let (demo, files) = (Demo::new(), around::files());
        let states = states::all(&demo, &files);
        Self {
            demo,
            files,
            states,
        }
    }
}

/// Что видно в каждом состоянии, пока ни на что не нажали: по этому делят работу.
#[derive(Debug)]
pub(super) struct Looked {
    places: Vec<Vec<Place>>,
    /// Состояния, которые не открылись или в которых не на что нажать.
    pub(super) broken: BTreeSet<String>,
}

/// Открывает каждое состояние по разу и смотрит, что в нём есть.
pub(super) fn look(ground: &Ground, hands: usize) -> Looked {
    let seen = rounds::in_turn(hands, &ground.states, |state| {
        let fallen = Mutex::new(Found::default());
        let mut places = Vec::new();
        let is_whole = survive(&fallen, &state.name, || {
            let mut explorer = Explorer::new(ground, &fallen);
            let here = controls(explorer.stand(state, &[]));
            places.extend((0..here.len()).filter_map(|last| place_of(state, &[], &here[..=last])));
            if state.returns() {
                // Второй раз входят в него после каждой правки.
                state.enter(explorer.window());
            }
        });
        (places, is_whole)
    });
    let named = ground.states.iter().zip(&seen);
    let broken = named.filter(|(_, (places, is_whole))| places.is_empty() || !is_whole);
    Looked {
        broken: broken.map(|(state, _)| state.name.clone()).collect(),
        places: seen.into_iter().map(|(places, _)| places).collect(),
    }
}

/// Обходит состояния и нажимает в них на всё.
///
/// `proven` — имена, которые уже довели до ядра нажатиями с начала до конца: ради них на одно и то же по многу раз не жмут.
pub(super) fn press_everything(
    ground: &Ground,
    looked: &Looked,
    hands: usize,
    proven: BTreeSet<String>,
) -> Found {
    let mut found = Found::knowing(proven);
    let jobs = ground.states.iter().zip(&looked.places);
    let jobs = jobs.map(|(state, places)| {
        let places = places.clone();
        vec![Job::of(state, places)]
    });
    press_all(ground, hands, None, jobs.collect(), &mut found);
    again::try_again(ground, hands, &mut found);
    found.forget_what_was_reached();
    found
}

/// Обходит слой за слоем. В каждой группе — одно состояние: окно на него открывают одно.
fn press_all<'a>(
    ground: &'a Ground,
    hands: usize,
    label: Option<&str>,
    mut groups: Vec<Vec<Job<'a>>>,
    found: &mut Found,
) {
    while !groups.is_empty() {
        let mut deeper = Vec::new();
        for round in groups.chunks(rounds::ROUND) {
            let seen: Vec<&Vec<Place>> = round.iter().flatten().map(|job| &job.places).collect();
            let mut others = rounds::share(&seen, found).into_iter();
            let tasks: Vec<Vec<_>> = round
                .iter()
                .map(|group| {
                    group
                        .iter()
                        .zip(others.by_ref().take(group.len()))
                        .collect()
                })
                .collect();
            let opened = rounds::learn(hands, &tasks, found, |group, found| {
                let mut explorer = Explorer::new(ground, found);
                explorer.label = label;
                let mut opened = Vec::new();
                for (job, others) in group {
                    let is_whole = survive(found, &job.state.name, || {
                        explorer.job(job, others, &mut opened);
                    });
                    if !is_whole {
                        explorer.leave();
                    }
                }
                opened
            });
            deeper.extend(opened.into_iter().filter(|own| !own.is_empty()));
        }
        groups = deeper;
    }
}

/// Тот же обход, но одного состояния и одного управления: что на нём ловят правила, видно за секунды.
pub(super) fn press_one(ground: &Ground, state: &str, label: &str) -> Found {
    let state = ground.states.iter().find(|own| own.name.contains(state));
    let state = state.expect("состояние обхода");
    let mut found = Found::default();
    let jobs = vec![vec![Job::of(state, Vec::new())]];
    press_all(ground, 1, Some(label), jobs, &mut found);
    found
}

/// Поток с запасом стека: окно неоптимизированной сборки рисуется глубоко, а обход ещё и заходит в меню внутри меню.
pub(super) fn started<'scope>(
    scope: &'scope Scope<'scope, '_>,
    work: impl FnOnce() + Send + 'scope,
) -> ScopedJoinHandle<'scope, ()> {
    let hand = Builder::new()
        .name("рука обхода".to_owned())
        .stack_size(STACK);
    hand.spawn_scoped(scope, work).expect("поток обхода")
}

/// Обходит одно место. Упало — место назовут, а остальное обойдут: одно сломанное состояние не должно стоить целого обхода. Отвечает, устояло ли: упавшее окно дальше не годится.
pub(super) fn survive(found: &Mutex<Found>, place: &str, walk: impl FnOnce()) -> bool {
    let is_whole = catch_unwind(AssertUnwindSafe(walk)).is_ok();
    if !is_whole {
        found.lock().unwrap().fallen.insert(place.to_owned());
    }
    is_whole
}

/// Состояние окна и нажатое в нём по дороге.
#[derive(PartialEq)]
struct Spot {
    state: String,
    way: Vec<(ControlKey, usize, PointerButton)>,
}

impl Spot {
    fn of(state: &State, way: &[Step]) -> Self {
        let way = way
            .iter()
            .map(|own| (own.control.key(), own.nth, own.button));
        Self {
            state: state.name.clone(),
            way: way.collect(),
        }
    }
}

pub(super) struct Explorer<'a> {
    ground: &'a Ground,
    found: &'a Mutex<Found>,
    ready: Option<Ready>,
    /// Где окно стоит сейчас, если с тех пор в нём ничего не изменилось: вести его туда же второй раз незачем.
    stands: Option<Spot>,
    /// Нажимают только на управления с этой подписью и на то, что они откроют.
    label: Option<&'a str>,
    /// Сколько нажатий довели до дела.
    deeds: usize,
}

impl<'a> Explorer<'a> {
    pub(super) const fn new(ground: &'a Ground, found: &'a Mutex<Found>) -> Self {
        Self {
            ground,
            found,
            ready: None,
            stands: None,
            label: None,
            deeds: 0,
        }
    }

    /// Обходит одно место. Что при этом открылось, складывает в `deeper`.
    fn job<'job>(
        &mut self,
        job: &Job<'job>,
        others: &BTreeSet<Place>,
        deeper: &mut Vec<Job<'job>>,
    ) {
        let spot = (job.state, job.way.as_slice());
        match &job.new {
            None => self.level(spot, None, others, deeper),
            Some(rows) if job.way.last().is_some_and(Step::is_list) => {
                self.list(spot, rows, others, deeper);
            }
            Some(new) => {
                let keys: HashSet<_> = new.iter().map(Control::key).collect();
                self.level(spot, Some(&keys), others, deeper);
            }
        }
    }

    /// Нажимает на всё, до чего доходит рука. `only` — в открывшемся нажимают лишь на новое, `others` — на что в этом круге нажмут другие.
    fn level<'job>(
        &mut self,
        (state, way): (&'job State, &[Step]),
        only: Option<&HashSet<ControlKey>>,
        others: &BTreeSet<Place>,
        deeper: &mut Vec<Job<'job>>,
    ) {
        let here = controls(self.stand(state, way));
        {
            let mut found = self.found.lock().unwrap();
            found.see(&here);
            found.compare(&state.name, &here);
        }
        for (index, control) in here.iter().enumerate() {
            if only.is_some_and(|only| !only.contains(&control.key())) {
                continue;
            }
            if way.is_empty() && self.label.is_some_and(|own| control.label != own) {
                continue;
            }
            let like = here[..index].iter();
            let nth = like.filter(|own| own.is_same(control)).count();
            let step_on = |place: &Place, button| Step {
                control: control.clone(),
                nth,
                button,
                place: place.clone(),
            };
            let place = match self.news((state, way), &here[..=index], others) {
                News::Press(place) => place,
                News::Later(place) => {
                    let step = step_on(&place, PointerButton::Primary);
                    self.found.lock().unwrap().keep_for_later(Empty {
                        state: state.name.clone(),
                        way: way.to_vec(),
                        step,
                    });
                    continue;
                }
                News::Nothing => continue,
            };
            let step = |button| step_on(&place, button);
            self.stand(state, way);
            // Меню по правой кнопке есть у немногих: где его не нашлось, в других состояниях его уже не ищут. Не открылось — окно осталось как было, и возвращать его в
            // начало незачем.
            let has_no_menu = self
                .found
                .lock()
                .unwrap()
                .without_menu
                .contains(&place.kind);
            let menu = match has_no_menu {
                true => Outcome::Nothing,
                false => self.press(state, way, step(PointerButton::Secondary)),
            };
            self.stand(state, way);
            let opened = self.press(state, way, step(PointerButton::Primary));
            for outcome in [menu, opened] {
                if let Outcome::Opened(opened) = outcome {
                    deeper.push(Job {
                        state,
                        way: way.iter().cloned().chain([opened.by]).collect(),
                        new: Some(opened.new),
                        places: opened.places,
                    });
                }
            }
        }
    }

    /// Строки списка доводят до одного и того же, поэтому берут их, пока каждое обещанное имя не сбудется: первой стоит выбранная, и от неё ничего не меняется.
    fn list<'job>(
        &mut self,
        (state, way): (&'job State, &[Step]),
        rows: &[Control],
        others: &BTreeSet<Place>,
        deeper: &mut Vec<Job<'job>>,
    ) {
        if let Some(skipped) = rows.len().checked_sub(ROWS).filter(|count| *count > 0) {
            let list = way.last().expect("список открыт").control.plain();
            let mut found = self.found.lock().unwrap();
            let most = found.skipped_rows.entry(list).or_default();
            *most = skipped.max(*most);
        }
        let mut kept: HashSet<&Vec<String>> = HashSet::new();
        for row in rows.iter().take(ROWS) {
            if kept.contains(&row.deeds) {
                continue;
            }
            let before = self.ended_in_a_deed();
            let only = HashSet::from([row.key()]);
            self.level((state, way), Some(&only), others, deeper);
            if self.ended_in_a_deed() > before {
                kept.insert(&row.deeds);
            }
        }
    }

    /// Сколько нажатий этой руки уже довели до дела.
    const fn ended_in_a_deed(&self) -> usize {
        self.deeds
    }

    /// Стоит ли нажать на последнее из `shown`, и каким его записать.
    fn news(
        &self,
        (state, way): (&State, &[Step]),
        shown: &[Control],
        others: &BTreeSet<Place>,
    ) -> News {
        let Some(place) = place_of(state, way, shown) else {
            let disabled = shown
                .last()
                .filter(|own| !own.is_enabled && !own.is_waiting);
            if let Some(control) = disabled {
                let mut found = self.found.lock().unwrap();
                let kind = kind_of(state, way, control);
                found.miss(kind, Unpressed::Disabled, &state.name);
            }
            return News::Nothing;
        };
        let mut found = self.found.lock().unwrap();
        if found.wants(&place) && !others.contains(&place) {
            found.record(&place).times += 1;
            return News::Press(place);
        }
        match found.is_settled(&place) {
            true => News::Nothing,
            false => News::Later(place),
        }
    }

    /// Нажимает в окне, которое уже стоит в конце пути.
    fn press(&mut self, state: &State, way: &[Step], step: Step) -> Outcome {
        let stood = self.stands.take();
        let window = &mut self.ready.as_mut().expect("окно в конце пути").window;
        let Some(control) = reached_by(window, &step) else {
            let mut found = self.found.lock().unwrap();
            // Не дотянулись — и попыткой это не считают: достанут в другом состоянии. Правая кнопка попытки и не тратила.
            if step.button == PointerButton::Primary {
                found.record(&step.place).times -= 1;
            }
            found.miss(step.place.kind, Unpressed::Covered, &state.name);
            return Outcome::Nothing;
        };
        let before = controls(window);
        let chosen = chosen_clips(window);
        let proof = press(window, &control, step.button);
        self.deeds += usize::from(!proof.is_empty());
        let after = controls(window);
        let has_changed = after != before;
        let new = appeared(&before, after.clone());
        // Нажатие выделило клип. Что при этом открывается, обходят состояния самих клипов: там и курсор стоит где надо.
        let is_choice = step.button == PointerButton::Primary && chosen_clips(window) != chosen;
        let is_place = is_choice || new.len() > MENU;
        let has_opened = proof.is_empty() && !new.is_empty() && !is_place;
        let is_open = has_opened && way.len() < DEEPEST;
        {
            let mut found = self.found.lock().unwrap();
            found.see(&new);
            if has_opened {
                found.open(&control, &new);
            }
            if has_opened && !is_open {
                found.too_deep.insert(control.plain());
            }
        }
        let outcome = if is_open {
            let keys: HashSet<_> = new.iter().map(Control::key).collect();
            let inside: Vec<Step> = way.iter().chain([&step]).cloned().collect();
            let places = (0..after.len()).filter(|index| keys.contains(&after[*index].key()));
            let places = places.filter_map(|last| place_of(state, &inside, &after[..=last]));
            Outcome::Opened(Box::new(Opened {
                places: places.collect(),
                by: step.clone(),
                new,
            }))
        } else if has_changed || !proof.is_empty() {
            Outcome::Changed
        } else {
            if step.button == PointerButton::Secondary {
                let mut found = self.found.lock().unwrap();
                found.without_menu.insert(step.place.kind.clone());
            }
            self.stands = stood;
            Outcome::Nothing
        };
        if step.button == PointerButton::Primary || !proof.is_empty() {
            let is_dragged = is_dragged(&control);
            self.note((state, way), step, (control, is_dragged), proof);
        }
        outcome
    }

    /// На это нажали ещё раз.
    pub(super) fn count(&self, place: &Place) {
        self.found.lock().unwrap().record(place).times += 1;
    }

    /// Записывает, что вышло из нажатия, и ему самому, и всему, чем его открыли.
    pub(super) fn note(
        &self,
        (state, way): (&State, &[Step]),
        step: Step,
        (control, is_dragged): (Control, bool),
        proof: Proof,
    ) {
        let mut found = self.found.lock().unwrap();
        found.reached.extend(proof.proven().cloned());
        for place in way.iter().map(|own| &own.place).chain([&step.place]) {
            let record = found.record(place);
            record.proven.extend(proof.proven().cloned());
        }
        let has_proven = proof.proven().any(|name| control.deeds.contains(name));
        if !has_proven && !control.deeds.is_empty() {
            found.empty.push(Empty {
                state: state.name.clone(),
                way: way.to_vec(),
                step: step.clone(),
            });
        }
        found.pressed.push(Pressed {
            state: state.name.clone(),
            way: way.iter().map(|step| step.control.told()).collect(),
            steps: way.to_vec(),
            step,
            control,
            proof,
            is_dragged,
        });
    }

    /// Окно, которое уже стоит в конце пути.
    pub(super) fn window(&mut self) -> &mut Window {
        self.stands = None;
        &mut self.ready.as_mut().expect("окно в конце пути").window
    }

    /// Дальше будет другое состояние: прежнее окно ему не годится.
    pub(super) fn leave(&mut self) {
        self.ready = None;
        self.stands = None;
    }

    /// Окно в конце пути. Что с ним сделают дальше, обход уже не узнает.
    pub(super) fn at(&mut self, state: &State, way: &[Step]) -> &mut Window {
        self.stand(state, way);
        self.window()
    }

    /// Приводит окно в конец пути. Прежнее возвращают в начало, а не вышло — открывают новое.
    fn stand(&mut self, state: &State, way: &[Step]) -> &mut Window {
        let spot = Spot::of(state, way);
        if self.stands.as_ref() == Some(&spot) {
            return &mut self.ready.as_mut().expect("окно в конце пути").window;
        }
        let (demo, files) = (&self.ground.demo.project, &self.ground.files);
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
                settings: window.app().workspace.settings().clone(),
                window,
            }
        });
        let window = &mut self.ready.insert(ready).window;
        walk(window, way);
        self.stands = Some(spot);
        window
    }
}

impl Ready {
    /// Возвращает окно в начало пути. `None` — нажатие оставило след, который так не убрать.
    fn back(mut self, state: &State) -> Option<Self> {
        // Заказанное ещё в пути и легло бы уже в следующий проект. А закрытое окно не рисует ничего.
        let is_closed = controls(&self.window).is_empty();
        if is_closed || !self.window.app().asked_works.is_empty() {
            return None;
        }
        // Рука убрана с окна: под мышью у клипов и плиток видно лишнее. Окошко поверх всего закрывают, как закрыл бы человек.
        self.window.harness.event(Event::PointerGone);
        let context = self.window.harness.ctx.clone();
        // В окошке бывает открыт и список: тогда первый Escape закрывает его, а окошко — следующий.
        for _ in 0..DEEPEST {
            if context.memory(|memory| memory.top_modal_layer().is_none()) {
                break;
            }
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
        if self.window.app().workspace.settings() != &self.settings {
            let settings = WorkspaceSettings::clone(&self.settings);
            self.window.app().change_settings(|own| *own = settings);
        }
        let memory = self.memory.clone();
        self.window.harness.ctx.memory_mut(|own| *own = memory);
        self.window.app().state = self.state.clone();
        if is_other {
            state.enter(&mut self.window);
        } else {
            self.window.settle();
        }
        let now = controls(&self.window);
        (now == self.controls).then_some(self)
    }
}

fn same(now: &[Control], step: &Step) -> Option<Control> {
    let mut like = now.iter().filter(|own| own.is_same(&step.control));
    like.nth(step.nth).cloned()
}

/// Проходит путь до открытого окошка или меню.
pub(super) fn walk(window: &mut Window, way: &[Step]) {
    for step in way {
        if let Some(found) = reached_by(window, step) {
            press(window, &found, step.button);
        }
    }
}

/// То же управление в нынешнем кадре, и до него можно дотянуться. Уехавшее за край прокрутки рука сначала подвозит.
pub(super) fn reached_by(window: &mut Window, step: &Step) -> Option<Control> {
    reach(window, |shown| same(shown, step))
}

pub(super) fn reach(
    window: &mut Window,
    find: impl Fn(&[Control]) -> Option<Control>,
) -> Option<Control> {
    let found = find(&controls(window))?;
    if found.is_reachable {
        return Some(found);
    }
    bring(window, &found);
    find(&controls(window)).filter(|own| own.is_reachable)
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

/// Каким записать последнее из `shown`. `None` — на него сейчас не нажать: оно выключено или закрыто вопросом.
fn place_of(state: &State, way: &[Step], shown: &[Control]) -> Option<Place> {
    let (control, before) = shown.split_last()?;
    // Сначала ответят на вопрос, а под ним всё то же окно: его обходят без вопроса.
    if control.is_waiting || !control.is_enabled {
        return None;
    }
    let is_other = |own: &Control| own.is_like(control) && own.about != control.about;
    let is_second = !control.deeds.is_empty() && before.iter().any(is_other);
    let is_row = way.last().is_some_and(Step::is_list);
    let rank = match (is_row, is_second) {
        (true, _) => Rank::Row,
        (false, true) => Rank::Second,
        (false, false) => Rank::First,
    };
    Some(Place {
        kind: kind_of(state, way, control),
        rank,
    })
}

/// По чему управление узнают в разных состояниях окна.
pub(super) fn kind_of(state: &State, way: &[Step], control: &Control) -> Kind {
    // Вкладка инспектора и строка эффекта у каждого клипа открывают своё.
    let is_inspector = control.place.left() > states::INSPECTOR_FROM;
    let whose = match control.deeds.is_empty() && is_inspector {
        true => state.name.as_str(),
        false => "",
    };
    // Строку узнают вместе со списком: «24» среди частот кадров — не та же кнопка, что любое другое число в окне.
    let told = match way.last() {
        Some(list) if list.is_list() => format!("{}: {}", list.control.plain(), control.label),
        _ => control.plain(),
    };
    (format!("{told}{whose}"), control.deeds.clone())
}

/// Ведут ли такое управление рукой, а не щёлкают.
pub(super) fn is_dragged(control: &Control) -> bool {
    matches!(control.role, Role::Slider | Role::SpinButton) || control.deeds == [OUTLINED]
}

/// Нажимает так, как это делает рука с управлением такого вида.
pub(super) fn press(window: &mut Window, control: &Control, button: PointerButton) -> Proof {
    let before = Before::of(window);
    let middle = control.middle();
    if button == PointerButton::Secondary {
        window.click_at(middle, button, Modifiers::NONE);
        return before.proof(window);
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
            let proof = before.proof(window);
            if !proof.is_empty() {
                return proof;
            }
            let again = Before::of(window);
            drag(window, middle, Vec2::new(-24.0, 0.0));
            return again.proof(window);
        }
        Role::TextInput | Role::MultilineTextInput => {
            window.click_at(middle, button, Modifiers::NONE);
            type_in(window);
        }
        // Предмет на картинке обводят рамкой.
        _ if is_dragged(control) => drag(window, middle - OUTLINE / 2.0, OUTLINE),
        _ => window.click_at(middle, button, Modifiers::NONE),
    }
    before.proof(window)
}

/// Набирает вместо прежнего. Число годится и полю имени, и полю времени, и формуле.
pub(super) fn type_in(window: &mut Window) {
    window.press(Modifiers::CTRL | Modifiers::COMMAND, Key::A);
    window.harness.event(Event::Text("77".to_owned()));
    window.settle();
    window.press(Modifiers::NONE, Key::Enter);
}

pub(super) fn drag(window: &mut Window, from: Pos2, by: Vec2) {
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
