//! Числа о картинке: те же, что в самом кадре, и с причиной у каждого перевода цвета.
use super::*;
use crate::{
    model::{
        creative::{EffectKind, EffectPlacement},
        effects::BuiltInEffect,
        ids::{ClipId, EffectId},
        project::Place as DocumentPlace,
    },
    music_tests::{after, clip_named, wire},
    ports::{
        asker::Asker,
        frames::{FrameCraft, FrameInput, Handing, frame_of},
    },
    test_support::knob,
};
use media_engine::test_support::{media, own_gpu};
use std::{path::PathBuf, sync::atomic::AtomicBool};

const EYES: [Right; 2] = [Right::ReadFrames, Right::ReadProject];

/// Кадр один к одному с файлом: масштаб чисел не меняет.
pub(super) fn within() -> Value {
    json!({ "width": 320, "height": 180 })
}

/// Четыре полосы — чёрная, белая, красная и серая — в файле без единой пометки цвета. Декодирует его процессор.
fn stripes() -> PathBuf {
    media(
        "untagged-stripes.avi",
        "-f lavfi -i color=black:s=320x180:r=30:d=2,\
drawbox=x=80:y=0:w=80:h=180:color=white:t=fill,\
drawbox=x=160:y=0:w=80:h=180:color=0xc02020:t=fill,\
drawbox=x=240:y=0:w=80:h=180:color=0x707070:t=fill,\
scale=out_range=tv,format=yuv420p,setparams=range=unknown -c:v rawvideo",
    )
}

/// Полосы с этими правками, первая — первой.
pub(super) fn striped_film(effects: Vec<EffectKind>) -> (Project, ClipId, Vec<EffectId>) {
    let video = MediaStreams::only(MediaKind::Video);
    let mut project = film_of(&stripes(), video, 2.0);
    let clip = project.tracks()[0].clips()[0].id();
    let effects = effects.into_iter().map(|kind| {
        let placed = project.place_clip_effect(clip, kind, EffectPlacement::Last);
        placed.unwrap()
    });
    let effects = effects.collect();
    (project, clip, effects)
}

pub(super) fn brighter() -> EffectKind {
    let correction = EffectKind::from(BuiltInEffect::Correction);
    correction
        .with_value(knob("exposure"), &1.0.into())
        .unwrap()
}

fn gray() -> EffectKind {
    BuiltInEffect::Monochrome.into()
}

/// Точки кадра, который отдаёт сам `project.frame`.
pub(super) fn pixels(program: &Program, look: &Value) -> Vec<[u8; 3]> {
    let input = json!({ "at": "1s", "within": within(), "look": look });
    let lease = program.lease("project.frame", input).unwrap();
    let bytes = program.bytes(&lease);
    // Держать разом можно немного, а кадров здесь больше.
    program.ask(Request::Release { resource: lease.id });
    let points = bytes.as_chunks::<4>().0.iter();
    points
        .map(|[red, green, blue, _]| [*red, *green, *blue])
        .collect()
}

fn scopes(program: &Program, more: Value) -> Value {
    let mut input = json!({ "at": "1s", "within": within(), "levels": 256, "columns": 4 });
    let (Some(input), Some(more)) = (input.as_object_mut(), more.as_object()) else {
        panic!("ждали полей");
    };
    input.extend(more.clone());
    let input = Value::Object(input.clone());
    program.read("color.scopes", input, None).unwrap().items
}

/// Доля точек, про которые это верно.
fn share(pixels: &[[u8; 3]], is_it: impl Fn(&[u8; 3]) -> bool) -> f64 {
    pixels.iter().filter(|pixel| is_it(pixel)).count() as f64 / pixels.len() as f64
}

fn assert_near(told: &Value, expected: f64) {
    let told = told.as_f64().unwrap();
    assert!((told - expected).abs() < 1e-4, "{told} вместо {expected}");
}

/// Спрашивать о пути цвета можно хоть каждый кадр: тот же вопрос второй раз не рисуют, а процессору видеокарта не отдаёт ни байта, пока не
/// попросили чисел. Другой миг и другая версия — уже другой вопрос.
#[test]
fn asking_for_the_path_again_draws_nothing() {
    let (project, _, _) = striped_film(vec![brighter()]);
    let bench = Bench::without_card(project);
    let folder = TempDir::new("ports");
    let gpu = own_gpu();
    let kit = Kit {
        gpu: gpu.clone(),
        ..kit_in(&folder)
    };
    let mut craft = FrameCraft::new();
    let mut path = |at: &str| {
        let turn = bench.host.project_turn();
        let frozen = bench.host.frozen(turn, VariantId(1)).unwrap();
        let input = json!({ "at": at, "within": within() });
        let input: FrameInput = serde_json::from_value(input).unwrap();
        let about = (&frozen, DocumentPlace::MAIN);
        let order = frame_of(input, about, Handing::Texture, Asker::nobody());
        let (_, order) = order.unwrap();
        craft
            .colour_path(order, &kit, &AtomicBool::new(false))
            .unwrap()
    };
    let first = path("1s");
    assert!(first.about.lacking.is_empty() && !first.path.0.is_empty());
    assert!(Arc::ptr_eq(&first, &path("1s")));
    assert!(!Arc::ptr_eq(&first, &path("1.5s")));
    let again = path("1s");
    let editor = bench.program("editor", &[Right::ReadProject, Right::EditDirectly]);
    editor.edit("mark", "marker.add", json!({ "at": "2s" }));
    assert!(!Arc::ptr_eq(&again, &path("1s")), "версия уже другая");
    assert_eq!(gpu.told_processor(), 0);
}

/// Файл без пометок, две правки. Причина названа у каждого свойства, стадии идут по порядку, а картинка после названной правки та же,
/// что даёт `look` этой стадии.
#[test]
fn the_path_of_colour_names_every_stage_and_its_reason() {
    let (project, clip, effects) = striped_film(vec![brighter(), gray()]);
    let bench = Bench::new(project);
    let program = bench.program("colourist", &EYES);
    let input = json!({ "at": "1s", "within": within() });
    let told = program.read("color.path", input, None).unwrap().items;
    assert_eq!(told["frame"]["at"], "1s");
    assert_eq!(
        (&told["frame"]["width"], &told["frame"]["height"]),
        (&json!(320), &json!(180))
    );
    let stages = told["stages"].as_array().unwrap();
    let steps: Vec<_> = stages.iter().map(|own| own["step"].clone()).collect();
    assert_eq!(
        steps,
        [
            "developed",
            "converted",
            "effect",
            "converted",
            "effect",
            "converted",
            "laid",
            "shown",
            "written"
        ],
        "{told:#}"
    );
    let clip = format!("clip:{}", clip.value());
    assert!(stages[..7].iter().all(|own| own["clips"] == json!([clip])));
    let source = &stages[0]["source"];
    assert_eq!(
        source["matrix"],
        json!({ "is": "bt601", "because": "no_tag_small_taken_as_bt601" })
    );
    assert_eq!(
        source["curve"],
        json!({ "is": "rec709", "because": "no_tag_taken_as_bt709" })
    );
    assert_eq!(source["range"]["because"], "no_tag_taken_as_limited");
    assert_eq!(stages[0]["because"], "straight");
    assert_eq!(stages[0]["capture"]["points"], json!(["source"]));
    assert_eq!(stages[1]["because"], "step_needs");
    // Коррекция считает в свете, чёрно-белое — в шкале глаза: между ними цвет переводят.
    let own = [(&stages[2], "light"), (&stages[4], "grade")];
    for ((stage, space), effect) in own.into_iter().zip(&effects) {
        assert_eq!(
            (&stage["takes"], &stage["gives"]),
            (&json!(space), &json!(space))
        );
        let effect = format!("effect:{}", effect.value());
        assert_eq!(stage["effect"], effect);
        let look = json!({ "show": "after_effect", "clip": clip, "effect": effect });
        assert_eq!(stage["look"], look);
    }
    assert_eq!(stages[5]["because"], "canvas_needs");
    assert_eq!(
        (&stages[6]["blend"], &stages[6]["gives"]),
        (&json!("normal"), &json!("screen"))
    );
    assert_eq!(stages[8]["matrix"], "bt709");
    // Вид цвета на входе стадии — тот, что вышел из прежней.
    for pair in stages.windows(2) {
        for field in ["takes", "from"] {
            if let Some(takes) = pair[1].get(field) {
                assert_eq!(*takes, pair[0]["gives"], "{pair:#?}");
            }
        }
    }
    // Последняя правка клипа — готовый кадр.
    let finished = pixels(&program, &json!({ "show": "finished" }));
    assert_eq!(pixels(&program, &stages[4]["look"]), finished);
    assert_ne!(pixels(&program, &stages[2]["look"]), finished);
}

/// Кадр перед правкой — это кадр после прежней, а перед первой — без правок вовсе.
#[test]
fn a_frame_can_be_taken_before_and_after_any_effect() {
    let (project, clip, effects) = striped_film(vec![brighter(), gray()]);
    let bench = Bench::new(project);
    let program = bench.program("colourist", &EYES);
    let clip = format!("clip:{}", clip.value());
    let at = |show: &str, effect: usize| {
        let effect = format!("effect:{}", effects[effect].value());
        pixels(
            &program,
            &json!({ "show": show, "clip": clip, "effect": effect }),
        )
    };
    let bare = pixels(&program, &json!({ "show": "bare", "clips": [clip] }));
    assert_eq!(at("before_effect", 0), bare);
    assert_ne!(at("after_effect", 0), bare);
    assert_eq!(at("before_effect", 1), at("after_effect", 0));
    let is_gray = |pixels: &[[u8; 3]]| {
        let [red, green, blue] = pixels[180 * 160 + 200];
        red.abs_diff(green) < 3 && green.abs_diff(blue) < 3
    };
    assert!(!is_gray(&at("before_effect", 1)));
    assert!(is_gray(&at("after_effect", 1)));

    let look = json!({ "show": "after_effect", "clip": clip, "effect": "effect:999" });
    let input = json!({ "at": "1s", "look": look });
    let refused = program.lease("project.frame", input).unwrap_err();
    assert_eq!(refused.code, RefusalCode::NotFound);
}

/// Приборы и байты кадра говорят об одном: те же доли считает проверка по самим точкам.
#[test]
fn the_scopes_count_the_very_pixels_of_the_frame() {
    let (project, clip, effects) = striped_film(vec![brighter()]);
    let bench = Bench::new(project);
    let program = bench.program("colourist", &EYES);
    let clip = format!("clip:{}", clip.value());
    let effect = format!("effect:{}", effects[0].value());
    let before = json!({ "show": "before_effect", "clip": clip, "effect": effect });
    for look in [json!({ "show": "finished" }), before] {
        let pixels = pixels(&program, &look);
        let told = scopes(&program, json!({ "look": look }));
        assert_eq!(told["points"], pixels.len());
        assert_eq!(told["color"]["stage"], "display");
        assert_near(
            &told["burnt"],
            share(&pixels, |own| own.iter().all(|it| *it >= 254)),
        );
        assert_near(
            &told["crushed"],
            share(&pixels, |own| own.iter().all(|it| *it <= 1)),
        );
        for (channel, name) in ["red", "green", "blue"].into_iter().enumerate() {
            let levels = told["histogram"][name].as_array().unwrap();
            assert_eq!(levels.len(), 256);
            for (level, told) in levels.iter().enumerate() {
                assert_near(
                    told,
                    share(&pixels, |own| usize::from(own[channel]) == level),
                );
            }
            // Четыре столбца — четыре полосы: внутри каждой уровень один.
            let wave = told["waveform"][name].as_array().unwrap();
            for (column, told) in wave.iter().enumerate() {
                let pixel = pixels[180 / 2 * 320 + column * 80 + 40][channel];
                let level = f64::from(pixel) / 255.0;
                let [low, high] = [0, 1].map(|edge| told[edge].as_f64().unwrap());
                assert!(
                    low - 0.01 <= level && level <= high + 0.01,
                    "{column} {told}"
                );
            }
        }
        // Цвет есть у одной полосы из четырёх, и смотрит он в сторону красного: вверх и левее.
        let vectorscope = &told["vectorscope"];
        let neutral = vectorscope["neutral"].as_f64().unwrap();
        assert!((neutral - 0.75).abs() < 0.02, "{neutral}");
        let directions = vectorscope["directions"].as_array().unwrap();
        let strongest = directions
            .iter()
            .max_by(|one, other| {
                let share = |own: &Value| own["share"].as_f64().unwrap();
                share(one).total_cmp(&share(other))
            })
            .unwrap();
        let from = strongest["from_degrees"].as_f64().unwrap();
        assert!((90.0..135.0).contains(&from), "{strongest}");
        assert!(strongest["mean"].as_f64() <= strongest["most"].as_f64());
    }
}

/// Коротко по умолчанию, а место ограничивает счёт и названо в ответе.
#[test]
fn the_scopes_are_short_and_may_be_about_one_place() {
    let bench = Bench::new(drawn_film());
    let program = bench.program("colourist", &EYES);
    let input = json!({ "at": "1s", "within": within() });
    let told = program.read("color.scopes", input, None).unwrap().items;
    assert_eq!(told["histogram"]["luma"].as_array().unwrap().len(), 32);
    assert_eq!(told["waveform"]["luma"].as_array().unwrap().len(), 32);
    assert_eq!(told["is_only_place"], false);
    let clip = bench.document().tracks()[0].clips()[0].id().value();
    let place = json!({ "place": { "clip": format!("clip:{clip}") } });
    let own = scopes(&program, place);
    assert_eq!(own["is_only_place"], true);
    // Белый прямоугольник занимает часть кадра, и внутри него чёрного нет.
    let (whole, own_points) = (
        told["points"].as_u64().unwrap(),
        own["points"].as_u64().unwrap(),
    );
    assert!(0 < own_points && own_points < whole, "{own_points} {whole}");
    assert_eq!(own["crushed"], 0.0);
    assert!(told["crushed"].as_f64().unwrap() > 0.0);
}

#[test]
fn numbers_of_a_frame_need_its_right_a_card_and_its_moment() {
    let bench = Bench::new(drawn_film());
    let reader = bench.program("reader", &[Right::ReadProject, Right::ReadSound]);
    let program = bench.program("colourist", &EYES);
    for query in ["color.path", "color.scopes"] {
        let refused = reader.read(query, json!({ "at": "1s" }), None).unwrap_err();
        assert_eq!(refused.code, RefusalCode::Forbidden, "{query}");
        let late = program.read(query, json!({ "at": "9s" }), None);
        assert_eq!(reason(&late.unwrap_err()), reasons::MOMENT_OUTSIDE);
        let odd = program.read(query, json!({ "at": "1s", "odd": 1 }), None);
        assert_eq!(reason(&odd.unwrap_err()), reasons::MESSAGE_MALFORMED);
    }
    let bench = Bench::without_card(drawn_film());
    let program = bench.program("colourist", &EYES);
    let refused = program.read("color.scopes", json!({ "at": "1s" }), None);
    assert_eq!(reason(&refused.unwrap_err()), reasons::CARD_NOT_OPENED);
}

/// Слова причин и видов цвета описаны прямо в схеме ответа: словарь программа берёт оттуда.
#[test]
fn the_reasons_are_described_in_the_answer_itself() {
    let bench = Bench::without_card(drawn_film());
    let list = Readings::list(&*bench.resources);
    let path = list.iter().find(|own| own.id == "color.path").unwrap();
    let schema = path.output.to_string();
    for word in [
        "no_tag_taken_as_bt709",
        "no_tag_small_taken_as_bt601",
        "recording_differs",
        "canvas_needs",
        "У файла нет пометки: приняли BT.709.",
    ] {
        assert!(schema.contains(word), "{word}");
    }
}

/// Клип с правкой и чужая звезда рядом. Правки у звезды нет, и место по ней не посчитать: раньше молча считали весь клип.
#[test]
fn an_effect_of_another_clip_is_refused() {
    let (project, clip, effects) = striped_film(vec![brighter()]);
    let project = after(
        &project,
        json!([{"op": "clip.connect", "input": {"new": {
            "name": "Звезда", "content": {"shape": {"kind": "star"}},
            "timeline": {"start": "0s", "end": "2s"}}}}]),
    );
    let star = wire(clip_named(&project, "Звезда"));
    let effect = format!("effect:{}", effects[0].value());
    let bench = Bench::new(project);
    let program = bench.program("colourist", &EYES);
    let why = |query: &str, field: &str, value: Value| {
        let mut input = json!({ "at": "1s", "within": within() });
        input[field] = value;
        let refused = match query {
            "project.frame" => program.lease(query, input).map(drop),
            _ => program.read(query, input, None).map(drop),
        };
        let refused = refused.expect_err("чужая правка сошла за свою");
        assert_eq!(refused.code, RefusalCode::NotFound);
        refused.field.unwrap_or_default()
    };
    let foreign = json!({ "clip": star, "effect": effect });
    assert_eq!(
        &*why("color.scopes", "place", foreign.clone()),
        "place.effect"
    );
    let look = json!({ "show": "reach", "clip": star, "effect": effect });
    assert_eq!(&*why("project.frame", "look", look), "look.effect");
    let look = json!({ "show": "without_effects", "effects": [foreign] });
    assert_eq!(&*why("project.frame", "look", look), "look.effects.effect");
    let own = json!({ "clip": wire(clip), "effect": effect });
    let told = scopes(&program, json!({ "place": own }));
    assert_eq!(told["is_only_place"], true);
}

/// Правка действует на вырезанный предмет, а его ещё не вырезали. Сама картинка без правок готова, но место посчитано не то, и это сказано.
#[test]
fn a_place_that_is_not_cut_out_yet_makes_the_numbers_a_draft() {
    let (project, clip, effects) = striped_film(vec![brighter()]);
    let effect = format!("effect:{}", effects[0].value());
    let mask = json!([{"op": "mask.add", "input": {
        "clip": wire(clip), "owner": {"effect": effect},
        "mask": {"shape": "object", "object": {"shown_at": "1s",
            "clues": [{"at": [0.4, 0.5], "side": "object"}]}}}}]);
    let bench = Bench::new(after(&project, mask));
    let program = bench.program("colourist", &EYES);
    let bare = json!({ "show": "bare", "clips": [wire(clip)] });
    let whole = scopes(&program, json!({ "look": bare }));
    assert_eq!(whole["frame"]["is_draft"], false, "{whole:#}");
    let place = json!({ "clip": wire(clip), "effect": effect });
    let told = scopes(&program, json!({ "look": bare, "place": place }));
    assert_eq!(told["frame"]["is_draft"], true);
    assert_eq!(told["frame"]["lacking"], json!(["object_mask"]));
}
