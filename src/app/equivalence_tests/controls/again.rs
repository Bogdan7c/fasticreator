//! Ещё один заход к тому, что обещало имя и само ни до чего не довело. Щелчком из исходного положения доказать можно не всё: выбранное уже выбрано, сбрасывать нечего,
//! а клип двигают, а не щёлкают. Рука поступает как человек: сначала трогает соседнее управление того же дела, потом тянет, потом щёлкает дважды.
use super::{
    found::{Empty, Found, Kind, Place, Rank, listed},
    hand::{
        Explorer, Step, drag, is_dragged, kind_of, press, reach, reached_by, started, survive,
        type_in, walk,
    },
    listed::Listed,
    proof::Before,
    screen::{Control, appeared, controls},
    states::State,
};
use crate::{app::editing_tests::Window, test_support::TempDir};
use egui::{Modifiers, PointerButton, Vec2, accesskit::Role};
use operations::demo::Demo;
use std::{
    collections::{BTreeMap, VecDeque},
    iter,
    sync::{Arc, Mutex},
};

/// Столько из открытого пробуют: первым в списке часто стоит уже выбранное.
const INSIDE: usize = 6;
/// Столько соседей пробуют с каждой стороны.
const NEIGHBORS: usize = 2;
/// Из скольких положений окна пробуют одно управление.
const PLACES: usize = 2;
/// Столько ручек одного раздела пробуют с ключом: ставят ключи они одной дорогой.
const KEYED: usize = 3;

/// Потянуть вбок и вниз. Шаг больше порога, с которого egui считает движение рукой.
const PULLS: [Vec2; 3] = [
    Vec2::new(30.0, 0.0),
    // Стоящее у края в ту сторону не поедет.
    Vec2::new(-30.0, 0.0),
    Vec2::new(0.0, 16.0),
];

/// Ставит ключ ручке вместо постоянного значения.
const KEY: &str = "key.set";

/// Как ещё подступиться к управлению.
#[derive(Clone, Debug)]
enum Way {
    Click,
    /// Управление открывает список или окошко: нажать в нём на то, что обещает то же. Число — которое по счёту.
    Into(usize),
    /// Сначала нажать на соседнее с этим номером на экране.
    After(usize),
    Pull(Vec2),
    /// Щёлкнуть по числу и набрать другое.
    Type,
    Twice,
}

/// Управление, которому нужен ещё один заход.
struct Left {
    /// Где на него уже нажали впустую.
    tried: Vec<Empty>,
    /// Где его только видели.
    seen: Vec<Empty>,
}

impl Left {
    fn name(&self) -> String {
        let place = self.tried.iter().chain(&self.seen).next();
        place.map_or_else(String::new, |own| {
            format!("{}: {}", own.state, own.step.control.told())
        })
    }
}

/// Обходит всё, что само ещё ничего не доказало, по потоку на руку.
pub(super) fn try_again(
    (demo, files): (&Demo, &Arc<TempDir>),
    states: &[State],
    hands: usize,
    found: &Mutex<Found>,
) {
    let left = unproven(found);
    // Сначала обычным щелчком там, где его ещё не трогали: чаще всего дело было в состоянии окна. По состояниям, а не по управлениям: окно на каждое состояние открывают одно.
    let mut by_state: BTreeMap<&str, Vec<&Empty>> = BTreeMap::new();
    for place in left.iter().flat_map(|own| &own.seen) {
        by_state.entry(&place.state).or_default().push(place);
    }
    let by_state = Mutex::new(VecDeque::from_iter(by_state));
    each_hand(hands, || {
        let next = || by_state.lock().unwrap().pop_front();
        while let Some((name, places)) = next() {
            let mut explorer = Explorer::new(demo, files, found);
            for place in places {
                if is_proven(found, place) {
                    continue;
                }
                let is_whole = survive(found, name, || {
                    explorer.clicks(state_of(states, place), place);
                });
                if !is_whole {
                    explorer.leave();
                }
            }
        }
    });
    let left = Mutex::new(left);
    each_hand(hands, || {
        let next = || left.lock().unwrap().pop_front();
        while let Some(own) = next() {
            survive(found, &own.name(), || {
                let mut explorer = Explorer::new(demo, files, found);
                let mut tried = own.tried.iter().take(PLACES);
                let _ = tried.any(|place| {
                    explorer.leave();
                    is_proven(found, place) || explorer.insists(state_of(states, place), place)
                });
            });
        }
    });
    let keyed = Mutex::new(knobs_without_keys(found));
    each_hand(hands, || {
        let next = || keyed.lock().unwrap().pop_front();
        while let Some(place) = next() {
            survive(found, &place.state, || {
                let mut explorer = Explorer::new(demo, files, found);
                explorer.sets_a_key(state_of(states, &place), &place);
            });
        }
    });
}

pub(super) fn each_hand(hands: usize, work: impl Fn() + Sync) {
    std::thread::scope(|scope| {
        let hands: Vec<_> = (0..hands).map(|_| started(scope, &work)).collect();
        for hand in hands {
            hand.join().expect("рука обхода");
        }
    });
}

/// Доказало ли оно уже хоть что-то из обещанного.
fn is_proven(found: &Mutex<Found>, place: &Empty) -> bool {
    let place = &place.step.place;
    found
        .lock()
        .unwrap()
        .record(place)
        .proves_any_of(&place.kind.1)
}

fn state_of<'a>(states: &'a [State], place: &Empty) -> &'a State {
    let mut states = states.iter();
    let own = states.find(|state| state.name == place.state);
    own.expect("состояние обхода")
}

/// Управления, которые не доказали ничего из обещанного. Ради тех, о ком уже сказано почему, заново по всем состояниям не ходят.
fn unproven(found: &Mutex<Found>) -> VecDeque<Left> {
    let first = Listed::of(include_str!("self_unproven.txt"));
    let second = Listed::of(include_str!("second_unproven.txt"));
    let mut found = found.lock().unwrap();
    let mut left: BTreeMap<Kind, Vec<Empty>> = BTreeMap::new();
    for own in std::mem::take(&mut found.empty) {
        let place = &own.step.place;
        let kind = place.kind.clone();
        let is_explained = match place.rank {
            Rank::First => first.has(&listed(&kind)),
            Rank::Second => second.has(&listed(&kind)),
            Rank::Row => false,
        };
        if !is_explained && !found.record(place).proves_any_of(&kind.1) {
            left.entry(kind).or_default().push(own);
        }
    }
    let mut later = std::mem::take(&mut found.later);
    let left = left.into_iter().map(|(kind, tried)| {
        let seen = later.remove(&kind).unwrap_or_default();
        Left { tried, seen }
    });
    left.collect()
}

/// По нескольку ручек из каждого раздела, где ключа ещё никто не поставил.
fn knobs_without_keys(found: &Mutex<Found>) -> VecDeque<Empty> {
    let found = found.lock().unwrap();
    let mut chosen: BTreeMap<&Vec<String>, Vec<Empty>> = BTreeMap::new();
    for own in &found.pressed {
        let names = &own.control.deeds;
        let is_keyed = found.proves_together(names, KEY);
        if names.len() < 2 || !names.iter().any(|name| name == KEY) || is_keyed {
            continue;
        }
        let same = chosen.entry(names).or_default();
        let is_known = same
            .iter()
            .any(|known| known.step.place.kind == own.step.place.kind);
        if same.len() < KEYED && !is_known && own.is_dragged {
            same.push(Empty {
                state: own.state.clone(),
                way: own.steps.clone(),
                step: own.step.clone(),
            });
        }
    }
    chosen.into_values().flatten().collect()
}

impl Explorer<'_> {
    /// Нажимает так, как нажал бы в первый заход, и сначала внутрь того, что оно открывает.
    fn clicks(&mut self, state: &State, place: &Empty) -> bool {
        self.at(state, &place.way);
        self.tries(state, place, &Way::Click) || {
            let opens = self.opens(state, place);
            (0..opens).any(|index| {
                self.at(state, &place.way);
                self.goes_into(state, place, index)
            })
        }
    }

    /// Пробует управление всеми способами, пока оно не докажет хоть одного имени.
    fn insists(&mut self, state: &State, place: &Empty) -> bool {
        let here = controls(self.at(state, &place.way));
        let opens = self.opens(state, place);
        for way in ways(&here, &place.step, opens) {
            let window = self.at(state, &place.way);
            let is_proven = match way {
                Way::Into(index) => self.goes_into(state, place, index),
                Way::After(index) if !touches(window, &here, index) => continue,
                _ => self.tries(state, place, &way),
            };
            if is_proven {
                return true;
            }
        }
        false
    }

    /// Что открывает это управление из того, что обещает его же дела.
    fn opened(&mut self, state: &State, place: &Empty) -> Vec<Control> {
        let window = self.at(state, &place.way);
        let Some(control) = reached_by(window, &place.step) else {
            return Vec::new();
        };
        let before = controls(window);
        press(window, &control, PointerButton::Primary);
        let new = appeared(&before, controls(window)).into_iter();
        let has_same = |own: &Control| own.deeds.iter().any(|name| control.deeds.contains(name));
        new.filter(|own| own.is_enabled && has_same(own)).collect()
    }

    fn opens(&mut self, state: &State, place: &Empty) -> usize {
        self.opened(state, place).len().min(INSIDE)
    }

    /// Открывает и нажимает внутри. Доказанное засчитывают и тому, что открыло.
    fn goes_into(&mut self, state: &State, place: &Empty, index: usize) -> bool {
        let opened = self.opened(state, place);
        let Some(inner) = opened.get(index) else {
            return false;
        };
        let way: Vec<Step> = place.way.iter().chain([&place.step]).cloned().collect();
        let like = opened[..index]
            .iter()
            .filter(|own| own.key() == inner.key());
        let step = Step {
            control: inner.clone(),
            nth: like.count(),
            button: PointerButton::Primary,
            place: Place {
                kind: kind_of(state, &way, inner),
                rank: match place.step.is_list() {
                    true => Rank::Row,
                    false => Rank::First,
                },
            },
        };
        let inside = Empty {
            state: place.state.clone(),
            way,
            step,
        };
        self.tries(state, &inside, &Way::Into(index))
    }

    /// Ставит ручке ключ её же кнопкой, а потом ведёт саму ручку: теперь она правит ключ.
    fn sets_a_key(&mut self, state: &State, place: &Empty) {
        let window = self.at(state, &place.way);
        let knob = place.step.control.knob();
        let wanted = format!("Add {knob} keyframe");
        let here = controls(window);
        let Some(index) = here.iter().position(|own| own.label.starts_with(&wanted)) else {
            return;
        };
        if touches(window, &here, index) {
            let _ = self.tries(state, place, &Way::After(index));
        }
    }

    /// Доказало ли управление что-нибудь этим способом.
    fn tries(&mut self, state: &State, place: &Empty, way: &Way) -> bool {
        let window = self.window();
        let found = reached_by(window, &place.step).or_else(|| {
            // Нажатие на соседнюю строку закрыло меню: его открывают снова.
            walk(window, &place.way);
            reached_by(window, &place.step)
        });
        let Some(control) = found else {
            return false;
        };
        let middle = control.middle();
        let proof = match way {
            Way::Click | Way::Into(_) | Way::After(_) => {
                press(window, &control, PointerButton::Primary)
            }
            Way::Pull(by) => {
                let before = Before::of(window);
                drag(window, middle, *by);
                before.proof(window)
            }
            Way::Type => {
                let before = Before::of(window);
                window.click_at(middle, PointerButton::Primary, Modifiers::NONE);
                type_in(window);
                before.proof(window)
            }
            Way::Twice => {
                let before = Before::of(window);
                window.click_at(middle, PointerButton::Primary, Modifiers::NONE);
                // Строка меню закрыла его: второй щелчок достался бы тому, что лежит под ним.
                if reached_by(window, &place.step).is_some() {
                    window.click_at(middle, PointerButton::Primary, Modifiers::NONE);
                }
                before.proof(window)
            }
        };
        let has_proven = proof.proven().any(|name| control.deeds.contains(name));
        let is_dragged = matches!(way, Way::Pull(_)) || is_dragged(&control);
        let pressed = (control, is_dragged);
        self.note((state, &place.way), place.step.clone(), pressed, proof);
        has_proven
    }
}

/// Способы по порядку: внутрь открытого, ближние соседи того же дела, протяжки, двойной щелчок.
fn ways(here: &[Control], step: &Step, opens: usize) -> Vec<Way> {
    let own = &step.control;
    let same = (0..here.len()).filter(|index| here[*index].is_same(own));
    let Some(at) = same.clone().nth(step.nth) else {
        return Vec::new();
    };
    let is_neighbor = |index: &usize| {
        let other = &here[*index];
        *index != at && other.deeds == own.deeds && other.is_enabled && other.key() != own.key()
    };
    let before = (0..at).rev().filter(is_neighbor).take(NEIGHBORS);
    let after = (at..here.len()).filter(is_neighbor).take(NEIGHBORS);
    let pulls = PULLS.map(Way::Pull);
    let inside = (0..opens).map(Way::Into);
    let ways = inside.chain(before.chain(after).map(Way::After));
    let is_number = own.role == Role::SpinButton;
    let typed = is_number.then_some(Way::Type);
    let ways = ways.chain(pulls).chain(typed);
    ways.chain(iter::once(Way::Twice)).collect()
}

/// Нажимает на соседа. `false` — до него не дотянуться или от него ничего не поменялось: черновик в окошке меняется и без просьбы к ядру.
fn touches(window: &mut Window, here: &[Control], index: usize) -> bool {
    let wanted = here[index].key();
    let same = |shown: &[Control]| shown.iter().find(|own| own.key() == wanted).cloned();
    let Some(neighbor) = reach(window, same) else {
        return false;
    };
    let now = controls(window);
    let proof = press(window, &neighbor, PointerButton::Primary);
    proof.proven().next().is_some() || controls(window) != now
}
