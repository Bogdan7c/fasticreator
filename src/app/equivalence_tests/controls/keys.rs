//! Клавиши: каждое сочетание нажимают в разных состояниях окна, пока оно не исполнит того, что обещает его действие.
use super::{
    again::each_hand,
    around,
    found::Found,
    hand::{Explorer, survive},
    proof::{Before, Proof},
    states::{self, State},
};
use crate::ui::editor_request::{SHORTCUTS, Shortcut};
use egui::{Key, Modifiers};
use operations::demo::Demo;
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

/// Нажимает каждое сочетание в каждом состоянии, пока не исполнится обещанное.
pub(super) fn press_every_chord(demo: &Demo, hands: usize) -> BTreeMap<String, Pressed> {
    let files = around::files();
    let found = Mutex::new(Found::default());
    let pressed: Mutex<BTreeMap<String, Pressed>> = Mutex::default();
    let states = states::all(demo, &files);
    let left = Mutex::new(states.iter().enumerate());
    each_hand(hands, || {
        // Замок отпускают до нажатий: иначе работала бы одна рука.
        let next = || left.lock().unwrap().next();
        while let Some((number, state)) = next() {
            survive(&found, &state.name, || {
                let mut explorer = Explorer::new(demo, &files, &found);
                for chord in chords() {
                    let is_enough = {
                        let mut pressed = pressed.lock().unwrap();
                        let own = pressed.entry(told(&chord)).or_default();
                        match chord.0.action.leads_to() {
                            [] => number >= QUIET_STATES,
                            _ => !own.proven.is_empty(),
                        }
                    };
                    if !is_enough {
                        let proof = press(&mut explorer, state, &chord);
                        let mut pressed = pressed.lock().unwrap();
                        let own = pressed.entry(told(&chord)).or_default();
                        own.take(&proof, chord.0.action.leads_to(), &state.name);
                    }
                }
            });
        }
    });
    let found = found.into_inner().unwrap();
    assert!(found.fallen.is_empty(), "{:?}", found.fallen);
    pressed.into_inner().unwrap()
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
