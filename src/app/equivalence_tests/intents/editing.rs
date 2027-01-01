//! Монтаж, клип и отказы.
use super::*;
use crate::app::{
    equivalence_tests::start::{LENGTH, TONE, id},
    tests::ruler_band,
};
use serde_json::json;

checked! {
    a_marker_is_put_by_every_way: MARKER,
    a_marker_is_removed_by_every_way: NO_MARKER,
    a_split_is_the_same_by_every_way: SPLIT,
    a_removal_is_the_same_by_every_way: DELETE,
    a_reversed_clip_is_the_same_by_every_way: REVERSE,
    a_graphic_is_the_same_by_every_way: FOLD,
    a_graphic_is_broken_apart_by_every_way: BREAK,
    an_end_is_cut_off_by_every_way: CUT_OFF,
    copies_are_gone_by_every_way: NO_COPIES,
    an_opacity_is_the_same_by_every_way: DIM,
    a_clip_is_switched_off_by_every_way: OFF,
    a_sound_goes_backward_by_every_way: BACKWARD,
    a_locked_track_refuses_every_way_alike: LOCKED,
}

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

/// Клип: пустить звук назад.
const REVERSE: Intent = Intent {
    name: "назад",
    covers: &["clip.set_reversed"],
    start: Start::plain,
    hand: |window, _| {
        click_chip(window, TONE);
        window.press(Modifiers::CTRL, Key::R);
    },
    program: |speaker, start| {
        let input = json!({ "clips": [id(start.tone)], "reversed": true });
        ask(speaker, "clip.set_reversed", input)
    },
    ends: DONE,
};

/// Монтаж: сложить фигуру в графику.
const FOLD: Intent = Intent {
    name: "графика из клипа",
    covers: &["graphic.fold"],
    start: Start::plain,
    hand: |window, _| {
        click_chip(window, "Rectangle");
        window.press(Modifiers::ALT, Key::G);
    },
    program: |speaker, start| {
        let input = json!({ "clips": [id(start.shape)] });
        ask(speaker, "graphic.fold", input)
    },
    ends: DONE,
};

/// Монтаж: разобрать графику обратно на клипы.
const BREAK: Intent = Intent {
    name: "разобрать графику",
    covers: &["graphic.break_apart"],
    start: || {
        let plain = Start::plain();
        let fold = ("graphic.fold", json!({ "clips": [id(plain.shape)] }));
        plain.prepared(&[fold])
    },
    hand: |window, start| {
        click_chip(window, &start.compound().1);
        window.press(Modifiers::ALT | Modifiers::SHIFT, Key::G);
    },
    program: |speaker, start| {
        let (_, _, clip) = start.compound_with_clip();
        ask(
            speaker,
            "graphic.break_apart",
            json!({ "clips": [id(clip)] }),
        )
    },
    ends: DONE,
};

/// Монтаж: отрезать у фигуры всё, что после плейхеда.
const CUT_OFF: Intent = Intent {
    name: "отрезать конец",
    covers: &["clip.trim_to"],
    start: Start::plain,
    hand: |window, _| {
        click_chip(window, "Rectangle");
        playhead_at_second(window, 1);
        window.press(Modifiers::ALT, Key::CloseBracket);
    },
    program: |speaker, start| {
        let input = json!({ "clips": [id(start.shape)], "edge": "end", "at": "1s" });
        ask(speaker, "clip.trim_to", input)
    },
    ends: DONE,
};

/// Копии фигуры больше не нужны: она снова одна.
const NO_COPIES: Intent = Intent {
    name: "без копий",
    covers: &["copies.remove"],
    start: || {
        let start = Start::plain();
        let copies = json!({ "clip": id(start.shape), "copies": { "values": { "count": 5.0 } } });
        start.prepared(&[("copies.add", copies)])
    },
    hand: |window, _| {
        click_chip(window, "Rectangle");
        click_shown(window, "Remove copies");
    },
    program: |speaker, start| {
        let input = json!({ "clip": id(start.shape) });
        ask(speaker, "copies.remove", input)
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

/// Клип: выключить фигуру, не убирая её.
const OFF: Intent = Intent {
    name: "выключить клип",
    covers: &["clip.set_enabled"],
    start: Start::plain,
    hand: |window, _| {
        click_chip(window, "Rectangle");
        window.press(Modifiers::NONE, Key::V);
    },
    program: |speaker, start| {
        let input = json!({ "clips": [id(start.shape)], "enabled": false });
        ask(speaker, "clip.set_enabled", input)
    },
    ends: DONE,
};

/// Клип: пустить звук задом наперёд.
const BACKWARD: Intent = Intent {
    name: "задом наперёд",
    covers: &["clip.set_reversed"],
    start: Start::plain,
    hand: |window, _| {
        click_chip(window, TONE);
        window.press(Modifiers::CTRL, Key::R);
    },
    program: |speaker, start| {
        let input = json!({ "clips": [id(start.tone)], "reversed": true });
        ask(speaker, "clip.set_reversed", input)
    },
    ends: DONE,
};

/// Метка под плейхедом.
const MARKER: Intent = Intent {
    name: "метка",
    covers: &["marker.add"],
    start: Start::plain,
    hand: |window, _| {
        playhead_at_second(window, 1);
        window.press(Modifiers::NONE, Key::M);
    },
    program: |speaker, _| ask(speaker, "marker.add", json!({ "at": "1s" })),
    ends: DONE,
};

/// Метку выбирают щелчком на линейке и убирают той же клавишей, что и клип. Стоит она не на первой секунде: туда стенд пробует поставить свою.
const NO_MARKER: Intent = Intent {
    name: "убрать метку",
    covers: &["marker.delete"],
    start: || Start::plain().prepared(&[("marker.add", json!({ "at": "2s" }))]),
    hand: |window, _| {
        let config = window.app().config.clone();
        let (.., height) = ruler_band(&window.harness.output().shapes, &config).unwrap();
        // Клип начинается вместе с монтажом и длится столько же: по нему видно, где на линейке вторая секунда.
        let chip = {
            let chips = window.harness.get_all_by_label_contains(TONE);
            let mut chips = chips.map(|node| node.rect());
            chips.find(|rect| rect.top() > height).unwrap()
        };
        let second = chip.left() + chip.width() * 2.0 / LENGTH as f32;
        window.click_at(Pos2::new(second, height), PRIMARY, Modifiers::NONE);
        window.press(Modifiers::NONE, Key::Delete);
    },
    program: |speaker, start| {
        let marker = start.project.markers()[0].id().value();
        let input = json!({ "marker": format!("marker:{marker}") });
        ask(speaker, "marker.delete", input)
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
