//! Клавиши: каждое сочетание нажимают в разных состояниях окна, пока оно не исполнит того, что обещает его действие.
use super::{
    found::Found,
    hand::{Explorer, survive},
    proof::{Before, Proof},
    rounds,
    states::State,
    walk::Ground,
};
use crate::ui::editor_request::{SHORTCUTS, Shortcut};
use egui::{Key, Modifiers};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Mutex,
};

/// Столько состояний довольно клавише, которая до ядра не доводит: она не должна исполнять ничего ни в одном.
const QUIET_STATES: usize = 6;

/// Что вышло из одного сочетания.
#[derive(Debug, Default)]
pub(super) struct Pressed {
    /// Имена из обещанных, которые оно исполнило.
    pub(super) proven: BTreeSet<String>,
    /// Чего его действие не обещало, и где это случилось.
    pub(super) undeclared: BTreeMap<String, String>,
    /// Отказы ядра, и где они случились.
    pub(super) refused: BTreeMap<String, String>,
}

/// Сочетание и действие за ним, как их читает человек.
pub(super) fn told((shortcut, modifiers, key): &(&Shortcut, Modifiers, Key)) -> String {
    format!("{} — {modifiers:?} {key:?}", shortcut.label)
}

/// Все сочетания окна.
pub(super) fn chords() -> impl Iterator<Item = (&'static Shortcut, Modifiers, Key)> {
    SHORTCUTS.iter().flat_map(|shortcut| {
        let keys = shortcut.keys().iter();
        keys.map(move |(modifiers, key)| (shortcut, *modifiers, *key))
    })
}

/// Нажимает каждое сочетание в каждом состоянии, пока не исполнится обещанное. Кругами: что исполнилось в прошлом круге, в следующем уже не нажимают.
pub(super) fn press_every_chord(ground: &Ground, hands: usize) -> BTreeMap<String, Pressed> {
    let mut pressed: BTreeMap<String, Pressed> = BTreeMap::new();
    let states: Vec<_> = ground.states().iter().enumerate().collect();
    for round in states.chunks(rounds::ROUND) {
        let known = &pressed;
        let done = rounds::in_turn(hands, round, |(number, state)| {
            let fallen = Mutex::new(Found::default());
            let mut done = Vec::new();
            let is_whole = survive(&fallen, &state.name, || {
                let mut explorer = Explorer::new(ground, &fallen);
                for chord in chords() {
                    let own = known.get(&told(&chord));
                    let is_enough = match chord.0.action.leads_to() {
                        [] => *number >= QUIET_STATES,
                        _ => own.is_some_and(|own| !own.proven.is_empty()),
                    };
                    if !is_enough {
                        let proof = press(&mut explorer, state, &chord);
                        done.push((chord, proof));
                    }
                }
            });
            assert!(is_whole, "обход упал: {}", state.name);
            (&state.name, done)
        });
        for (state, done) in done {
            for (chord, proof) in done {
                let own = pressed.entry(told(&chord)).or_default();
                own.take(&proof, chord.0.action.leads_to(), state);
            }
        }
    }
    pressed
}

fn press(
    explorer: &mut Explorer<'_>,
    state: &State,
    (_, modifiers, key): &(&Shortcut, Modifiers, Key),
) -> Proof {
    let window = explorer.at(state, &[]);
    let before = Before::of(window);
    window.press(held(*modifiers), *key);
    before.proof(window)
}

impl Pressed {
    fn take(&mut self, proof: &Proof, promised: &[&str], state: &str) {
        let kept = proof.proven();
        let kept = kept.filter(|name| promised.contains(&name.as_str()));
        self.proven.extend(kept.cloned());
        let met = || state.to_owned();
        let undeclared = proof.undeclared(promised.iter().copied()).into_iter();
        let undeclared = undeclared.map(|name| (name.clone(), met()));
        self.undeclared.extend(undeclared);
        self.refused.extend(proof.refused().map(|why| (why, met())));
    }
}

/// Ctrl на этой машине — он же и главный модификатор: так их присылает система.
fn held(modifiers: Modifiers) -> Modifiers {
    match modifiers.ctrl || modifiers.command {
        true => modifiers | Modifiers::CTRL | Modifiers::COMMAND,
        false => modifiers,
    }
}
