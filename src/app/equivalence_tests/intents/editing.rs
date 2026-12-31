//! Монтаж, клип и отказы.
use super::*;
use crate::app::equivalence_tests::start::id;
use serde_json::json;

pub(super) const ALL: &[&Intent] = &[&SPLIT, &DELETE, &DIM, &LOCKED];

/// Монтаж: разрезать фигуру на второй секунде.
const SPLIT: Intent = Intent {
    name: "разрез",
    covers: &["clip.split"],
    start: Start::plain,
    hand: |window, _| {
        click_chip(window, "Rectangle");
        playhead_at_second(window, 1);
        window.press(Modifiers::CTRL, Key::B);
    },
    program: |speaker, start| {
        let input = json!({ "clips": [id(start.shape)], "at": "1s" });
        ask(speaker, "clip.split", input)
    },
    ends: DONE,
};

/// Монтаж: удалить клип.
const DELETE: Intent = Intent {
    name: "удаление",
    covers: &["clip.delete"],
    start: Start::plain,
    hand: |window, _| {
        click_chip(window, "Rectangle");
        window.press(Modifiers::NONE, Key::Delete);
    },
    program: |speaker, start| {
        let input = json!({ "clips": [id(start.shape)] });
        ask(speaker, "clip.delete", input)
    },
    ends: DONE,
};

/// Клип: сделать фигуру наполовину прозрачной.
pub(super) const DIM: Intent = Intent {
    name: "непрозрачность",
    covers: &["clip.set_look"],
    start: Start::plain,
    hand: |window, _| {
        click_chip(window, "Rectangle");
        type_number(window, "Opacity", "50");
    },
    program: |speaker, start| {
        let input = json!({ "clip": id(start.shape), "look": { "opacity": 50.0 } });
        ask(speaker, "clip.set_look", input)
    },
    ends: DONE,
};

/// Отказ: фигура на запертой дорожке не удаляется.
pub(super) const LOCKED: Intent = Intent {
    name: "удаление с запертой дорожки",
    covers: &[],
    start: || {
        let start = Start::plain();
        let track = start.track_of(start.shape);
        start.prepared(&[(
            "track.set_locked",
            json!({ "track": track, "locked": true }),
        )])
    },
    hand: |window, _| {
        click_chip(window, "Rectangle");
        window.press(Modifiers::NONE, Key::Delete);
    },
    program: |speaker, start| {
        let input = json!({ "clips": [id(start.shape)] });
        ask(speaker, "clip.delete", input)
    },
    ends: Ends::Refused("track.locked"),
};

#[test]
fn a_split_is_the_same_by_every_way() {
    all_ways_agree(&SPLIT);
}

#[test]
fn a_removal_is_the_same_by_every_way() {
    all_ways_agree(&DELETE);
}

#[test]
fn an_opacity_is_the_same_by_every_way() {
    all_ways_agree(&DIM);
}

#[test]
fn a_locked_track_refuses_every_way_alike() {
    all_ways_agree(&LOCKED);
}
