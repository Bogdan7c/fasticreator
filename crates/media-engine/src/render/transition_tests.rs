//! Переходы на простых картинках: встроенные и такие, каких рендер ещё не видел.
use super::{
    FrameRenderer,
    catalog_tests::{id, knob, own_gpu},
    fusion::RenderPace,
};
use crate::{
    error::EngineError,
    render::trial::try_out,
    test_support::{
        CANVAS, Pixels, assert_color, clip, gpu, media, range, read_pixels, seconds, segment,
        solid, timeline, transition,
    },
    timeline::{Sides, Timeline, Transition, VisualClip, VisualContent, VisualStyle},
};
use effect_catalog::{Effect, EffectFiles, Settings, built_in};
use property::{Curve, KnobValue};
use std::{path::PathBuf, sync::Arc};

const RED: [u8; 3] = [255, 0, 0];
const BLUE: [u8; 3] = [0, 0, 255];

fn picture(id: u64, file: PathBuf) -> VisualClip {
    let content = VisualContent::Media(segment(file, 0.0));
    clip(id, content, VisualStyle::default())
}

/// Зелёная половина слева, белая справа.
fn halves() -> PathBuf {
    media(
        "halves.png",
        "-f lavfi -i color=lime:s=640x360,drawbox=x=320:y=0:w=320:h=360:color=white:t=fill,format=rgb24 -frames:v 1",
    )
}

/// Красный кадр, склейка на первой секунде, синий кадр; переход — с 0,5 до 1,5.
fn montage(joined: Transition) -> Timeline {
    let (mut first, mut second) = (picture(1, solid("FF0000")), picture(2, solid("0000FF")));
    first.range = range(0.0, 1.0);
    second.range = range(1.0, 2.0);
    let mut montage = timeline(vec![vec![first, second]]);
    montage.visual_tracks[0].transitions = vec![joined];
    montage
}

fn renderer() -> FrameRenderer {
    FrameRenderer::new(gpu(), RenderPace::Offline)
}

fn shoot(renderer: &mut FrameRenderer, joined: &Transition, at: f64) -> Pixels {
    let montage = montage(joined.clone());
    let frame = renderer.render(&montage, seconds(at), CANVAS).unwrap();
    assert_eq!(frame.issues, vec![]);
    read_pixels(&frame)
}

fn named(name: &str) -> Transition {
    transition(name, &[], range(0.5, 1.5))
}

fn with(name: &str, knob: &str, value: KnobValue) -> Transition {
    let mut joined = named(name);
    joined.settings = joined.settings.with_value(id(knob), &value).unwrap();
    joined
}

/// Переход из одного файла; `rest` — ручки и поля прохода.
fn own(shader: &str, knobs: &str, pass: &str) -> Transition {
    let description = format!(
        "format_version = 1\nid = \"probe\"\nname = \"Probe\"\nabout = \"Test\"\n\
         category = \"Test\"\napplies_to = \"cut\"\n{knobs}\n\
         [[pass]]\nshader = \"probe.wgsl\"\n{pass}\n"
    );
    let files = EffectFiles::new(&description, [("probe.wgsl", shader)]);
    let effect = Arc::new(Effect::from_files(files).unwrap());
    Transition {
        settings: Settings::new(effect),
        ..named("cross_dissolve")
    }
}

/// Скачка на краях перехода нет: он начинается уходящим кадром и кончается приходящим.
#[test]
fn every_built_in_transition_starts_and_ends_with_the_clips_themselves() {
    let mut renderer = renderer();
    let places = [[0.02, 0.03], [0.5, 0.5], [0.97, 0.96]];
    for effect in built_in::transitions() {
        let joined = named(effect.id().as_str());
        let [start, middle, end] = [0.5, 1.0, 1.4999].map(|at| shoot(&mut renderer, &joined, at));
        for [x, y] in places {
            let is_close = |shown: [u8; 3], wanted: [u8; 3]| {
                shown.iter().zip(wanted).all(|(a, b)| a.abs_diff(b) <= 3)
            };
            assert!(
                is_close(start.at(x, y), RED),
                "{}: {:?}",
                effect.id(),
                start.at(x, y)
            );
            assert!(
                is_close(end.at(x, y), BLUE),
                "{}: {:?}",
                effect.id(),
                end.at(x, y)
            );
        }
        let is_untouched = places.iter().all(|[x, y]| middle.at(*x, *y) == RED);
        assert!(!is_untouched, "{} ничего не делает", effect.id());
    }
}

#[test]
fn the_knobs_of_a_transition_reach_the_picture() {
    let mut renderer = renderer();
    let mut sides = |joined: &Transition| {
        let shot = shoot(&mut renderer, joined, 1.0);
        [[0.1, 0.5], [0.9, 0.5], [0.5, 0.1], [0.5, 0.9]].map(|[x, y]| shot.at(x, y))
    };
    for (direction, wanted) in [
        ("left", [Some(RED), Some(BLUE), None, None]),
        ("right", [Some(BLUE), Some(RED), None, None]),
        ("up", [None, None, Some(RED), Some(BLUE)]),
        ("down", [None, None, Some(BLUE), Some(RED)]),
    ] {
        let joined = with("slide", "direction", KnobValue::Choice(id(direction)));
        for (shown, wanted) in sides(&joined).into_iter().zip(wanted) {
            if let Some(wanted) = wanted {
                assert_color(shown, wanted);
            }
        }
    }
    let upwards = sides(&with("wipe", "angle", 90.0.into()));
    assert_eq!(upwards[2..], [RED, BLUE], "край идёт снизу вверх");
    let green = KnobValue::Color([0.0, 1.0, 0.0, 1.0]);
    assert_color(sides(&with("fade_black", "color", green))[0], [0, 255, 0]);
}

/// Темп один на все переходы, и сами они о нём не знают.
#[test]
fn the_pace_decides_when_the_transition_happens() {
    let mut renderer = renderer();
    let late = Curve::new(vec![[0.0, 0.0], [0.5, 0.0], [1.0, 1.0]]).unwrap();
    let joined = with("cross_dissolve", "pace", KnobValue::Curve(late));
    assert_color(shoot(&mut renderer, &joined, 1.0).at(0.5, 0.5), RED);
    assert_color(shoot(&mut renderer, &joined, 1.4999).at(0.5, 0.5), BLUE);
}

/// Вторая картинка читается в любой точке и приходит в том виде цвета, который попросили.
#[test]
fn a_foreign_transition_reads_both_pictures_where_it_wants() {
    let mut renderer = renderer();
    let shader = "fn area(outgoing: LightPicture, incoming: GradePicture, at: Place) -> Screen {
    let mirrored = vec2f(1.0 - at.uv.x, at.uv.y);
    let next = light_to_screen(grade_to_light(look(incoming, mirrored)), at.tone);
    let now = light_to_screen(look(outgoing, at.uv), at.tone);
    return select(now, next, at.uv.y > 1.0 - at.progress);
}";
    let joined = own(shader, "", "with = [\"incoming\"]");
    let mut montage = montage(joined);
    let mut second = picture(2, halves());
    second.range = range(1.0, 2.0);
    montage.visual_tracks[0].clips[1] = second;
    let frame = renderer.render(&montage, seconds(1.0), CANVAS).unwrap();
    assert_eq!(frame.issues, vec![]);
    let pixels = read_pixels(&frame);
    assert_color(pixels.at(0.25, 0.25), RED);
    // Половины приходящей картинки поменялись местами.
    assert_color(pixels.at(0.25, 0.75), [255; 3]);
    assert_color(pixels.at(0.75, 0.75), [0, 255, 0]);
}

/// Негодный переход — это простая склейка, о которой сказано, а не чёрный кадр.
#[test]
fn a_broken_transition_becomes_a_cut_and_is_reported() {
    let mut renderer = renderer();
    let shader = "struct Params { lost: f32 }
fn pixel(outgoing: Screen, incoming: Screen, at: Place, p: Params) -> Screen { return incoming * p.lost; }";
    let montage = montage(own(shader, "", "with = [\"incoming\"]"));
    for (at, wanted) in [(0.9, RED), (1.1, BLUE)] {
        let frame = renderer.render(&montage, seconds(at), CANVAS).unwrap();
        let [issue] = &frame.issues[..] else {
            panic!("{:?}", frame.issues);
        };
        assert_eq!(issue.clip, 1);
        let EngineError::Shader { fault, .. } = &issue.error else {
            panic!("{:?}", issue.error);
        };
        assert!(fault.to_string().contains("lost"), "{fault}");
        assert_color(read_pixels(&frame).at(0.5, 0.5), wanted);
    }
}

#[test]
fn a_transition_is_tried_out_with_two_pictures() {
    let gpu = own_gpu();
    for effect in built_in::transitions() {
        let tried = try_out(&gpu, effect);
        assert!(tried.is_ok(), "{}: {tried:?}", effect.id());
    }
    let knobs = knob("size", "type = \"float\"\ndefault = 1\nslider = [0, 2]");
    let wrong = own(
        "fn pixel(outgoing: Screen, at: Place) -> Screen { return outgoing; }",
        &knobs,
        "with = [\"incoming\"]",
    );
    let error = try_out(&gpu, wrong.settings.effect()).unwrap_err();
    assert!(error.to_string().contains("extra pictures"), "{error}");
}

/// На краю клипа вторая сторона пуста: сквозь неё видна нижняя дорожка.
#[test]
fn a_clip_enters_from_nothing_and_leaves_into_nothing() {
    let (mut under, mut title) = (picture(1, solid("FF0000")), picture(2, solid("0000FF")));
    under.range = range(0.0, 4.0);
    title.range = range(1.0, 3.0);
    let mut renderer = renderer();
    let mut shot = |name: &str, sides, [start, end]: [f64; 2], at| {
        let mut scene = timeline(vec![vec![under.clone()], vec![title.clone()]]);
        scene.visual_tracks[1].transitions = vec![Transition {
            sides,
            ..transition(name, &[], range(start, end))
        }];
        let frame = renderer.render(&scene, seconds(at), CANVAS).unwrap();
        assert_eq!(frame.issues, vec![]);
        read_pixels(&frame)
    };
    let (entrance, exit) = (Sides::Entrance(2), Sides::Exit(2));
    let (first, last) = ([1.0, 2.0], [2.0, 3.0]);
    // Сдвиг влево: клип въезжает справа и уезжает влево.
    let arriving = shot("slide", entrance, first, 1.5);
    assert_color(arriving.at(0.2, 0.5), RED);
    assert_color(arriving.at(0.8, 0.5), BLUE);
    let leaving = shot("slide", exit, last, 2.5);
    assert_color(leaving.at(0.2, 0.5), BLUE);
    assert_color(leaving.at(0.8, 0.5), RED);
    // В своей середине и сразу за краем клип такой, каким был бы без перехода.
    assert_color(shot("slide", entrance, first, 2.5).at(0.5, 0.5), BLUE);
    assert_color(shot("slide", exit, last, 3.5).at(0.5, 0.5), RED);
    // Каждый встроенный переход годится для края и по дороге ни разу не пропадает совсем.
    for effect in built_in::transitions() {
        let name = effect.id().as_str().to_owned();
        assert_color(shot(&name, entrance, first, 1.0).at(0.5, 0.5), RED);
        let almost = shot(&name, entrance, first, 1.999).at(0.5, 0.5);
        assert!(almost[2] > 240, "{name}: {almost:?}");
        assert_color(shot(&name, exit, last, 2.0).at(0.5, 0.5), BLUE);
    }
}

#[test]
fn a_broken_entrance_leaves_the_clip_itself() {
    let mut clip = picture(1, solid("0000FF"));
    clip.range = range(0.0, 2.0);
    let broken = own(
        "fn pixel(outgoing: Screen, at: Place) -> Screen { return lost; }",
        "",
        "",
    );
    let mut scene = timeline(vec![vec![clip]]);
    let with = |sides| Transition {
        sides,
        range: range(0.0, 1.0),
        ..broken.clone()
    };
    let mut renderer = renderer();
    scene.visual_tracks[0].transitions = vec![with(Sides::Entrance(1))];
    let frame = renderer.render(&scene, seconds(0.1), CANVAS).unwrap();
    assert_eq!(frame.issues.len(), 1);
    assert_color(read_pixels(&frame).at(0.5, 0.5), BLUE);
    // Клипа с таким номером на дорожке нет: перехода нет тоже.
    scene.visual_tracks[0].transitions = vec![with(Sides::Entrance(7))];
    let frame = renderer.render(&scene, seconds(0.1), CANVAS).unwrap();
    assert_eq!(frame.issues, vec![]);
    assert_color(read_pixels(&frame).at(0.5, 0.5), BLUE);
}
