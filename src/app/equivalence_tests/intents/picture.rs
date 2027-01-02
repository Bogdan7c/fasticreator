//! Титр, графика, эффект, цвет, движение, физика и частицы.
use super::*;
use crate::app::equivalence_tests::start::{WORDS, id};
use serde_json::json;

checked! {
    a_title_text_is_the_same_by_every_way: TITLE,
    a_shape_width_is_the_same_by_every_way: WIDTH,
    an_effect_is_the_same_by_every_way: BLUR,
    an_effect_on_several_clips_is_the_same_by_every_way: BLUR_SEVERAL,
    an_effect_turned_off_is_the_same_by_every_way: SWITCH,
    an_exposure_is_the_same_by_every_way: EXPOSURE,
    a_keyframe_is_the_same_by_every_way: KEY,
    a_body_is_the_same_by_every_way: PHYSICS,
    particles_are_the_same_by_every_way: SNOW,
}

/// Титр: другой текст.
const TITLE: Intent = Intent {
    name: "текст титра",
    covers: &["title.write"],
    start: Start::plain,
    hand: |window, _| {
        click_chip(window, WORDS);
        {
            let nodes = window.harness.get_all_by_value(WORDS);
            let mut fields =
                nodes.filter(|node| node.accesskit_node().role() == Role::MultilineTextInput);
            fields.next().expect("поле текста титра").click();
        }
        window.settle();
        retype(window, "Привет");
        // Щелчок в стороне заканчивает набор.
        click_chip(window, "Rectangle");
    },
    program: |speaker, start| {
        let input = json!({ "clip": id(start.title), "text": "Привет" });
        ask(speaker, "title.write", input)
    },
    ends: DONE,
};

/// Графика: ширина фигуры.
const WIDTH: Intent = Intent {
    name: "ширина фигуры",
    covers: &["shape.set"],
    start: Start::plain,
    hand: |window, _| {
        click_chip(window, "Rectangle");
        type_number(window, "Width", "500");
    },
    program: |speaker, start| {
        let input = json!({ "clip": id(start.shape), "values": { "width": 500.0 } });
        ask(speaker, "shape.set", input)
    },
    ends: DONE,
};

/// Эффект: размытие из библиотеки на выделенную фигуру.
const BLUR: Intent = Intent {
    name: "эффект",
    covers: &["effect.add"],
    start: Start::plain,
    hand: |window, _| {
        click_chip(window, "Rectangle");
        click_leftmost(window, "Effects");
        window.click("Gaussian blur");
    },
    program: |speaker, start| {
        let kind = json!({ "named": { "name": "gaussian_blur" } });
        let input = json!({ "clip": id(start.shape), "kind": kind });
        ask(speaker, "effect.add", input)
    },
    ends: DONE,
};

/// Тот же эффект на два выделенных клипа разом. Программе для этого хватает одного пакета из двух добавлений.
const BLUR_SEVERAL: Intent = Intent {
    name: "эффект на несколько клипов",
    covers: &["effect.add"],
    start: Start::plain,
    hand: |window, start| {
        let chosen = [start.shape, start.title];
        window.app().state.set_selection(&chosen, false);
        window.settle();
        click_leftmost(window, "Effects");
        window.click("Gaussian blur");
    },
    program: |speaker, start| {
        let kind = json!({ "named": { "name": "gaussian_blur" } });
        let adds = [start.shape, start.title].map(|clip| {
            let input = json!({ "clip": id(clip), "kind": kind });
            ("effect.add", input)
        });
        speaker.edit(VariantId::MAIN, &adds)
    },
    ends: DONE,
};

/// Эффект выключают, не убирая: точка у его строки.
const SWITCH: Intent = Intent {
    name: "выключатель эффекта",
    covers: &["effect.set_enabled"],
    start: || {
        let start = Start::plain();
        let kind = json!({ "named": { "name": "gaussian_blur" } });
        let input = json!({ "clip": id(start.shape), "kind": kind });
        start.prepared(&[("effect.add", input)])
    },
    hand: |window, _| {
        click_chip(window, "Rectangle");
        window.open_inspector_tab("Color");
        click_shown(window, "Enable Gaussian blur");
    },
    program: |speaker, start| {
        let mut clips = start.project.clips_everywhere();
        let clip = clips.find(|own| own.id() == start.shape).expect("фигура");
        let effect = clip.effects().instances().first().expect("размытие").id();
        let input = json!({
            "clip": id(start.shape),
            "effect": format!("effect:{}", effect.value()),
            "enabled": false,
        });
        ask(speaker, "effect.set_enabled", input)
    },
    ends: DONE,
};

/// Цвет: экспозиция на вкладке цвета.
const EXPOSURE: Intent = Intent {
    name: "экспозиция",
    covers: &["effect.add"],
    start: Start::plain,
    hand: |window, _| {
        click_chip(window, "Rectangle");
        window.open_inspector_tab("Color");
        type_number(window, "Exposure", "1");
    },
    program: |speaker, start| {
        let kind = json!({ "named": { "name": "correction", "values": { "exposure": 1.0 } } });
        let input = json!({ "clip": id(start.shape), "kind": kind });
        ask(speaker, "effect.add", input)
    },
    ends: DONE,
};

/// Движение: ключ непрозрачности на второй секунде.
const KEY: Intent = Intent {
    name: "ключ",
    covers: &["key.set"],
    start: Start::plain,
    hand: |window, _| {
        click_chip(window, "Rectangle");
        playhead_at_second(window, 1);
        click_shown(window, "Add Opacity keyframe at the playhead");
    },
    program: |speaker, start| {
        let input = json!({
            "clip": id(start.shape), "knob": "opacity", "at": "1s", "value": 100.0,
        });
        ask(speaker, "key.set", input)
    },
    ends: DONE,
};

/// Физика: фигура падает.
const PHYSICS: Intent = Intent {
    name: "физика",
    covers: &["physics.add"],
    start: Start::plain,
    hand: |window, _| {
        click_chip(window, "Rectangle");
        window.harness.get_by_label("Add animation").scroll_to_me();
        window.settle();
        window
            .harness
            .get_by_role_and_label(Role::Button, "Add animation")
            .click();
        window.settle();
        window.click("Physics");
        window.click("Physics: Solid");
    },
    program: |speaker, start| {
        let input = json!({ "clip": id(start.shape) });
        ask(speaker, "physics.add", input)
    },
    ends: DONE,
};

/// Частицы: снег из библиотеки с начала монтажа.
const SNOW: Intent = Intent {
    name: "частицы",
    covers: &["clip.connect"],
    start: Start::plain,
    hand: |window, _| {
        click_leftmost(window, "Graphics");
        click_shown(window, "Snow");
    },
    program: |speaker, _| {
        let new = json!({
            "content": { "particles": { "preset": "snow" } },
            "timeline": { "start": "0s", "end": "4s" },
        });
        ask(speaker, "clip.connect", json!({ "new": new }))
    },
    ends: DONE,
};
