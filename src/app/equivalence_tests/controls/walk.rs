//! Весь обход: какие состояния обходят, в каком порядке и кому что достаётся. Само нажатие — в [`super::hand`].
use super::{
    again, around,
    found::{Found, Place},
    hand::{Explorer, Step, place_of, survive},
    rounds,
    screen::{Control, controls},
    states::{self, State},
};
use crate::test_support::TempDir;
use operations::demo::Demo;
use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex},
};

/// Образец, его файлы и все состояния окна, в которых его обходят.
pub(super) struct Ground {
    pub(super) demo: Demo,
    pub(super) files: Arc<TempDir>,
    states: Vec<State>,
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

/// Что предстоит обойти: состояние окна или открытое в нём.
pub(super) struct Job<'a> {
    pub(super) state: &'a State,
    pub(super) way: Vec<Step>,
    /// Нажимают только на это. `None` — на всё, что видно.
    pub(super) new: Option<Vec<Control>>,
    /// Каким запишут то, что здесь видно: по этому делят работу.
    pub(super) places: Vec<Place>,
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
