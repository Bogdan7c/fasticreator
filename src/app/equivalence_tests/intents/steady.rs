//! Стабилизация: рука выбирает её в инспекторе, программа — командой, а камеру у всех изучает одна служба.
use super::*;
use crate::{
    app::equivalence_tests::start::{STREET, id},
    state::steadiness::SteadyView,
};
use serde_json::json;

pub(super) const ALL: &[&Intent] = &[&SMOOTHED];

/// Тряску убирают впервые, со всеми обычными числами. Рука просит только плавности, и камеру служба изучает сама; программа может попросить её и прямо, а путь у обоих один.
const SMOOTHED: Intent = Intent {
    name: "плавная камера",
    covers: &["clip.set_steadiness", "stabilize.study"],
    start: Start::with_street,
    hand: |window, _| {
        click_chip(window, STREET);
        click_shown(window, "Smooth");
        wait_until(window, "путь готов", is_steadied);
    },
    program: |speaker, start| {
        let wish = json!({ "mode": "smooth", "strength": 50.0, "most_zoom": 15.0 });
        let clip = id(start.street_clip());
        let input = json!({ "clip": clip, "steadiness": wish });
        speaker.edit(VariantId::MAIN, &[("clip.set_steadiness", input)])?;
        let study = json!({ "clip": clip });
        speaker.work("stabilize.study", study).map(drop)
    },
    ends: DONE,
};

fn is_steadied(window: &mut Window) -> bool {
    matches!(window.app().state.steady, SteadyView::Ready { .. })
}

#[test]
fn a_camera_is_smoothed_the_same_by_every_way() {
    all_ways_agree(&SMOOTHED);
}
