//! Предметы на картинке: рука щёлкает по поверхности, программа называет её углы.
use super::*;
use crate::app::equivalence_tests::start::{CAR, STREET, WORDS, id};
use model_store::Presence;
use serde_json::json;

pub(super) const ALL: &[&Intent] = &[&ON_LABEL, &LOST_CAR];

/// Этикетка вокруг середины картинки. Числа — доли двойки: у руки и у программы они совпадают до бита.
const LABEL: [[f64; 2]; 4] = [
    [-0.125, -0.0625],
    [0.125, -0.0625],
    [0.125, 0.0625],
    [-0.125, 0.0625],
];

/// Надпись ложится на этикетку и едет за ней: поиск, предмет и привязка — одна запись истории.
const ON_LABEL: Intent = Intent {
    name: "надпись на этикетке",
    covers: &["tracking.object.search"],
    start: Start::with_street,
    hand: |window, _| {
        for model in ["edgetam", "da3-base"] {
            window.app().puts_model(model, Presence::Ready);
        }
        let label = projection::Quad(LABEL);
        window.app().fake_surfaces.will_find(&[label], 0);
        click_chip(window, WORDS);
        playhead_at_second(window, 2);
        choose_beside(window, "Follows", "Track an object…");
        let frame = window.harness.get_by_label("Object on the frame").rect();
        window.click_at(frame.center(), PRIMARY, Modifiers::NONE);
        wait_until(window, "предмет найден", |window| {
            let mut objects = window.app().document().tracked_objects().iter();
            objects.next().is_some()
        });
    },
    program: |speaker, start| {
        let corners = LABEL.map(|[x, y]| json!({ "x": x, "y": y }));
        let input = json!({
            "source": format!("media:{}", start.street.expect("видео").value()),
            "drawn_at": "0s",
            "outline": {
                "center": { "x": 0.0, "y": 0.0 },
                "size": { "x": 0.25, "y": 0.125 },
                "rotation": 0.0,
            },
            "surface": corners,
            "attach": { "who": { "clip": id(start.title) }, "at": "2s" },
        });
        speaker.work("tracking.object.search", input)
    },
    ends: DONE,
};

/// Машину потеряли на полсекунды: этот кусок пути ищут заново, а остальной не трогают.
const LOST_CAR: Intent = Intent {
    name: "потерянный кусок пути",
    covers: &["tracking.object.repair"],
    start: Start::with_a_lost_car,
    hand: |window, _| {
        click_chip(window, STREET);
        window.click(&format!("Next problem of {CAR}"));
        window.click("Track again");
        wait_until(window, "кусок найден", |window| {
            window.app().state.track_tool.searches.is_empty()
        });
    },
    program: |speaker, start| {
        let mut objects = start.project.tracked_objects().iter();
        let car = objects.next().expect("машина").id();
        let input = json!({
            "object": format!("tracked_object:{}", car.value()),
            "at": "1s",
        });
        speaker.work("tracking.object.repair", input)
    },
    ends: DONE,
};

#[test]
fn a_lost_part_is_found_the_same_by_every_way() {
    all_ways_agree(&LOST_CAR);
}

#[test]
fn a_title_lies_on_a_label_the_same_by_every_way() {
    all_ways_agree(&ON_LABEL);
}
