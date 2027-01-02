//! Движения руки: ползунок, клип на дорожке и его край, фигура на кадре, строка списка, меню по правой кнопке. Каждое доведено до конца и отменено одним шагом. До
//! каждой кнопки по отдельности доходит обход управлений (`controls`), а здесь сверяют само движение: куда рука привела, туда же ставит и программа.
//!
//! Рука не попадает в точное число, поэтому ведут до упора или до прилипания: конец такого движения известен заранее.
use super::*;
use crate::{
    app::{
        equivalence_tests::start::{LENGTH, id},
        shape_tests::points,
    },
    model::shape::ShapeKnob,
};
use egui::{PointerButton, Rect, Vec2};
use property::KnobValue;
use serde_json::json;

checked! {
    a_slider_dragged_to_its_end_is_the_same_by_every_way: SLIDER,
    a_clip_dragged_to_the_playhead_is_the_same_by_every_way: DRAGGED,
    an_edge_dragged_to_the_playhead_is_the_same_by_every_way: EDGE,
    a_shape_dragged_to_the_edge_of_the_frame_is_the_same_by_every_way: ON_FRAME,
    a_row_of_a_list_is_the_same_by_every_way: BLEND,
    a_row_of_a_menu_is_the_same_by_every_way: FROM_MENU,
}

const SHAPE: &str = "Rectangle";
/// Рука не доводит на столько: остальное делает прилипание.
const SHORT_OF: f32 = 2.0;

/// Плашка клипа на дорожке.
fn chip(window: &Window, label: &str) -> Rect {
    let nodes = window.harness.get_all_by_label_contains(label);
    let mut chips = nodes
        .map(|node| node.rect())
        .filter(|rect| rect.top() > TIMELINE_TOP);
    chips.next().expect("клипа нет на таймлайне")
}

/// Ведёт нажатой кнопкой от точки к точке, по дороге показывая движение дважды, как это делает рука.
fn drag(window: &mut Window, from: Pos2, to: Pos2) {
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PRIMARY,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let middle = from + (to - from) / 2.0;
    for event in [
        Event::PointerMoved(from),
        button(from, true),
        Event::PointerMoved(middle),
        Event::PointerMoved(to),
        button(to, false),
    ] {
        window.harness.event(event);
        window.harness.step();
    }
    window.settle();
}

/// Ползунок до самого левого края.
const SLIDER: Intent = Intent {
    name: "ползунок до упора",
    covers: &["clip.set_look"],
    start: Start::plain,
    hand: |window, _| {
        click_chip(window, SHAPE);
        {
            let slider = window
                .harness
                .get_by_role_and_label(Role::Slider, "Opacity");
            slider.scroll_to_me();
        }
        window.settle();
        let slider = window
            .harness
            .get_by_role_and_label(Role::Slider, "Opacity")
            .rect();
        let to = slider.left_center() - Vec2::new(slider.width(), 0.0);
        drag(window, slider.center(), to);
    },
    program: |speaker, start| {
        let input = json!({ "clip": id(start.shape), "look": { "opacity": 0.0 } });
        ask(speaker, "clip.set_look", input)
    },
    ends: DONE,
};

/// Клип ведут вправо, пока его начало не прилипнет к указателю времени.
const DRAGGED: Intent = Intent {
    name: "клип по дорожке",
    covers: &["clip.move"],
    start: Start::plain,
    hand: |window, _| {
        playhead_at_second(window, 1);
        let chip = chip(window, SHAPE);
        let second = chip.width() / LENGTH as f32;
        let from = chip.center();
        drag(window, from, from + Vec2::new(second - SHORT_OF, 0.0));
    },
    program: |speaker, start| {
        let track = track_of(start, start.shape);
        let input = json!({ "clip": id(start.shape), "to": track, "start": "1s" });
        ask(speaker, "clip.move", input)
    },
    ends: DONE,
};

/// Правый край клипа ведут назад, до указателя времени.
const EDGE: Intent = Intent {
    name: "край клипа",
    covers: &["clip.trim"],
    start: Start::plain,
    hand: |window, _| {
        playhead_at_second(window, 3);
        click_chip(window, SHAPE);
        let chip = chip(window, SHAPE);
        let second = chip.width() / LENGTH as f32;
        let from = Pos2::new(chip.right() - SHORT_OF, chip.center().y);
        drag(window, from, from - Vec2::new(second - SHORT_OF, 0.0));
    },
    program: |speaker, start| {
        let input = json!({ "clip": id(start.shape), "edge": "end", "at": "3s" });
        ask(speaker, "clip.trim", input)
    },
    ends: DONE,
};

/// Фигуру ведут влево, пока её край не прилипнет к краю кадра.
const ON_FRAME: Intent = Intent {
    name: "фигура на кадре",
    covers: &["clip.set_look"],
    start: Start::plain,
    hand: |window, start| {
        click_chip(window, SHAPE);
        let stage = window.harness.get_by_label("Project frame").rect();
        let scale = points(window);
        let [width, side] = sizes(start);
        let way = (width - side) / 2.0 * scale;
        // Ведут не за середину: там лежит надпись.
        let from = stage.center() + Vec2::new(-side / 3.0 * scale, 0.0);
        drag(window, from, from - Vec2::new(way - SHORT_OF, 0.0));
    },
    program: |speaker, start| {
        let [width, side] = sizes(start);
        let x = f64::from((side - width) / 2.0);
        let input = json!({ "clip": id(start.shape), "look": { "position_x": x } });
        ask(speaker, "clip.set_look", input)
    },
    ends: DONE,
};

/// Ширина кадра и ширина фигуры на нём.
fn sizes(start: &Start) -> [f32; 2] {
    let clip = start.project.clip(start.shape).expect("фигура");
    let shape = clip.shape().expect("фигура");
    let Some(KnobValue::Number(width)) = shape.value_at(ShapeKnob::Width.id(), Time::ZERO) else {
        panic!("ширина — число");
    };
    let frame = start.project.settings().frame_size();
    [frame.width() as f32, width]
}

/// Режим наложения из списка.
const BLEND: Intent = Intent {
    name: "строка списка",
    covers: &["clip.set_look"],
    start: Start::plain,
    hand: |window, _| {
        click_chip(window, SHAPE);
        choose_beside(window, "Blend mode", "Multiply");
    },
    program: |speaker, start| {
        let input = json!({ "clip": id(start.shape), "look": { "blend": "multiply" } });
        ask(speaker, "clip.set_look", input)
    },
    ends: DONE,
};

/// Клип выключают из меню по правой кнопке.
const FROM_MENU: Intent = Intent {
    name: "строка меню клипа",
    covers: &["clip.set_enabled"],
    start: Start::plain,
    hand: |window, _| {
        let at = chip(window, SHAPE).center();
        window.click_at(at, PointerButton::Secondary, Modifiers::NONE);
        window.settle();
        window.click("Disable clip");
    },
    program: |speaker, start| {
        let input = json!({ "clips": [id(start.shape)], "enabled": false });
        ask(speaker, "clip.set_enabled", input)
    },
    ends: DONE,
};

fn track_of(start: &Start, clip: ClipId) -> String {
    let mut tracks = start.project.tracks().iter();
    let track = tracks.find(|track| track.clips().iter().any(|own| own.id() == clip));
    format!("track:{}", track.expect("клип на дорожке").id().value())
}
