//! Предметы на картинке: рука щёлкает по поверхности, программа называет её углы.
use super::*;
use crate::app::{
    aim_desk::tests::{ON_FACE, drop_tile},
    equivalence_tests::start::{CAR, STREET, WORDS, id},
    object_desk::tests::{click, hover, middle, start_picking, wait},
};
use crate::{
    engine::mask_making::fake::MakingProgress, library::LibraryTab,
    state::object_search::CutoutView,
};
use media_engine::error::EngineError;
use model_store::Presence;
use protocol::VariantId;
use serde_json::json;

checked! {
    a_forgotten_object_is_gone_for_everyone: FORGOTTEN_CAR,
    a_path_is_found_again_in_another_video_by_every_way: CAR_IN_ANOTHER_VIDEO,
    a_path_is_said_to_be_right_by_every_way: RIGHT_CAR,
    a_cut_out_is_said_to_be_right_by_every_way: RIGHT_CUT_OUT,
    an_object_is_cut_out_again_by_every_way: CUT_AGAIN,
    a_lost_part_is_found_the_same_by_every_way: LOST_CAR,
    a_title_lies_on_a_label_the_same_by_every_way: ON_LABEL,
    a_blur_on_a_face_is_the_same_by_every_way: ON_A_FACE,
    an_object_is_picked_the_same_by_every_way: SHOWN,
}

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
        window.catch_up();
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
            "shown_on": id(start.street_clip()),
        });
        speaker.work("tracking.object.search", input).map(drop)
    },
    ends: DONE,
};

/// Размытие бросают на лицо: оно встаёт сразу, его ограничивает овал, и за лицом оно едет. Отменяется всё вместе. У программы это три просьбы, и каждая следующая дописывает прежнюю.
const ON_A_FACE: Intent = Intent {
    name: "размытие на лице",
    covers: &["tracking.attach"],
    start: Start::with_street,
    hand: |window, _| {
        window.app().puts_model("edgetam", Presence::Ready);
        window.app().state.library.select_tab(LibraryTab::Effects);
        playhead_at_second(window, 3);
        drop_tile(window, "Gaussian blur", ON_FACE, Modifiers::NONE);
        wait_until(window, "за лицом едут", |window| {
            let mut objects = window.app().document().tracked_objects().iter();
            objects.next().is_some()
        });
    },
    program: |speaker, start| {
        let street = start.street_clip();
        let kind = json!({ "named": { "name": "gaussian_blur" } });
        ask(
            speaker,
            "effect.add",
            json!({ "clip": id(street), "kind": kind }),
        )?;
        let effects = speaker.read("effect.list", json!({ "owner": id(street) }));
        let blur = effects[0]["effect"].clone();
        let main = |own: &protocol::Variant| own.id == VariantId::MAIN;
        let placed = speaker.variants().into_iter().find(main).expect("ветка");
        let [x, y] = ON_FACE;
        let input = json!({
            "clip": id(street),
            "effect": blur,
            "at": "3s",
            "point": { "x": x, "y": y },
            "completes": placed.revision,
        });
        let told = speaker.work("tracking.attach", input)?.remove(0);
        let mut search = told["search"].clone();
        search["attach"]["completes"] = told["revision"].clone();
        speaker.work("tracking.object.search", search).map(drop)
    },
    ends: DONE,
};

/// Предмет отмечают щелчком по середине кадра. Программе щёлкать нечем, и на кадр за неё смотрит служба.
const SHOWN: Intent = Intent {
    name: "предмет под щелчком",
    covers: &["masks.pick"],
    start: Start::with_street,
    hand: |window, _| {
        for model in ["edgetam", "vitmatte-small-composition-1k"] {
            window.app().puts_model(model, Presence::Ready);
        }
        click_chip(window, STREET);
        playhead_at_second(window, 3);
        start_picking(window);
        // Кадр под рукой разглядывают, когда плеер на нём постоял.
        wait(window);
        // Последнее действие — щелчок по кадру: после него кадров свёрнутое окно не получит.
        let middle = middle(window);
        hover(window, middle);
        click(window, middle, Modifiers::NONE);
    },
    program: |speaker, start| {
        let input = json!({
            "clip": id(start.street_clip()),
            "at": "3s",
            "points": [{ "at": { "x": 0.0, "y": 0.0 } }],
        });
        speaker.work("masks.pick", input).map(drop)
    },
    ends: Ends::Done {
        undo_in: VariantId::MAIN,
        lacks: &["object_mask"],
    },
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
        speaker.work("tracking.object.repair", input).map(drop)
    },
    ends: DONE,
};

fn car_of(start: &Start) -> String {
    let mut objects = start.project.tracked_objects().iter();
    let car = objects.next().expect("машина").id();
    format!("tracked_object:{}", car.value())
}

/// Видео подменили, а путь машины остался от прежнего: его находят заново целиком.
const CAR_IN_ANOTHER_VIDEO: Intent = Intent {
    name: "машина в другом видео",
    covers: &["tracking.object.track_again"],
    start: Start::with_a_car_from_the_former_video,
    hand: |window, _| {
        click_chip(window, STREET);
        click_shown(window, "Track again");
        wait_until(window, "путь найден", |window| {
            window.app().state.track_tool.searches.is_empty()
        });
    },
    program: |speaker, start| {
        let input = json!({ "object": car_of(start) });
        speaker.work("tracking.object.track_again", input).map(drop)
    },
    ends: DONE,
};

/// Видео подменили, а путь машины годится и для нового.
const RIGHT_CAR: Intent = Intent {
    name: "путь и так верен",
    covers: &["tracking.looks_right"],
    start: Start::with_a_car_from_the_former_video,
    hand: |window, _| {
        click_chip(window, STREET);
        click_shown(window, "Looks right");
    },
    program: |speaker, start| {
        let input = json!({ "object": car_of(start) });
        speaker.edit(VariantId::MAIN, &[("tracking.looks_right", input)])
    },
    ends: DONE,
};

/// Видео подменили, а вырезан предмет верно и на новом.
const RIGHT_CUT_OUT: Intent = Intent {
    name: "вырезано и так верно",
    covers: &["mask.looks_right"],
    start: Start::with_an_object_from_the_former_video,
    hand: |window, _| {
        click_chip(window, STREET);
        click_shown(window, "Looks right");
    },
    program: |speaker, start| {
        let (clip, mask) = start.shown_object();
        let mask = format!("mask:{}", mask.value());
        let input = json!({ "clip": id(clip), "mask": mask });
        speaker.edit(VariantId::MAIN, &[("mask.looks_right", input)])
    },
    ends: Ends::Done {
        undo_in: VariantId::MAIN,
        lacks: &["object_mask"],
    },
};

/// За машиной больше не следят.
const FORGOTTEN_CAR: Intent = Intent {
    name: "забытый предмет",
    covers: &["tracking.remove"],
    start: Start::with_a_lost_car,
    hand: |window, _| {
        click_chip(window, STREET);
        click_shown(window, "Remove track");
    },
    program: |speaker, start| {
        let mut objects = start.project.tracked_objects().iter();
        let car = objects.next().expect("машина").id();
        let car = format!("tracked_object:{}", car.value());
        speaker.edit(
            VariantId::MAIN,
            &[("tracking.remove", json!({ "object": car }))],
        )
    },
    ends: DONE,
};

/// С первого раза маска не вышла, и её вырезают ещё раз. Документа это не касается, а готово у всех одно и то же.
const CUT_AGAIN: Intent = Intent {
    name: "вырезать ещё раз",
    covers: &["masks.cut_out"],
    start: Start::with_a_shown_object,
    hand: |window, start| {
        let failure = MakingProgress::Failed(EngineError::NothingToTrack);
        window.app().fake_masks.state().progress = Some(failure);
        for model in ["edgetam", "vitmatte-small-composition-1k"] {
            window.app().puts_model(model, Presence::Ready);
        }
        click_chip(window, STREET);
        let (_, mask) = start.shown_object();
        window.app().state.edit_mask(mask);
        let is_seen = |window: &mut Window, is_it: fn(&CutoutView) -> bool| {
            let views = &window.app().state.cutouts.masks;
            views.get(&mask).is_some_and(is_it)
        };
        wait_until(window, "неудача", |window| {
            is_seen(window, |view| matches!(view, CutoutView::Failed(_)))
        });
        window.app().fake_masks.state().progress = Some(MakingProgress::Ready);
        click_shown(window, "Try again");
        wait_until(window, "маска готова", |window| {
            is_seen(window, |view| *view == CutoutView::Ready)
        });
    },
    program: |speaker, start| {
        let (clip, mask) = start.shown_object();
        let mask = format!("mask:{}", mask.value());
        let input = json!({ "clip": id(clip), "mask": mask });
        speaker.work("masks.cut_out", input).map(drop)
    },
    ends: Ends::Told {
        by: "masks.progress",
        about: |start| json!({ "clip": id(start.shown_object().0) }),
        lacks: &["object_mask"],
    },
};
