//! Подгонка цвета: рука берёт образец с экрана, программа называет тот же цвет числами, а меряет клип и правит его у всех одна служба.
use super::*;
use crate::app::{
    equivalence_tests::start::{STREET, id},
    sample_desk::tests::{matches_to_warm, warm_portrait},
    scope_desk::tests::measures_on_card,
};
use serde_json::json;

pub(super) const ALL: &[&Intent] = &[&MATCHED];

const MATCHED: Intent = Intent {
    name: "цвет под образец",
    covers: &["color.match"],
    start: Start::with_street,
    hand: |window, _| {
        measures_on_card(window);
        playhead_at_second(window, 3);
        click_chip(window, STREET);
        matches_to_warm(window);
    },
    program: |speaker, start| {
        let portrait = warm_portrait();
        let bands = portrait.bands().iter();
        let bands = bands.map(|band| json!({ "color": band.color, "spread": band.spread }));
        let bands: Vec<_> = bands.collect();
        let input = json!({
            "clip": id(start.street_clip()),
            "at": "3s",
            "sample": { "from": "measured", "bands": bands },
        });
        speaker.work("color.match", input).map(drop)
    },
    ends: DONE,
};

#[test]
fn a_clip_is_matched_the_same_by_every_way() {
    all_ways_agree(&MATCHED);
}
