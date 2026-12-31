//! Числа о звуке: те же, что в отсчётах, которые лягут в файл. Отсчёты берут ресурсом `project.sound` и меряют их здесь заново.
use super::{
    sounds::{TO_HEAR, tone_of},
    *,
};
use crate::{
    music_tests::{after, clip_named, falling, falling_named, opened, wire},
    shelves::Shelves,
    solids::on_purpose,
    sound_graphs::{SoundChoices, SoundGraphs},
};
use media_engine::{audio::LoudnessMeter, timeline::AudioFormat};
use protocol::PageOf;

const RATE: usize = 48_000;

/// Стол, на котором графы звука считает видеокарта.
fn on_card(project: Project) -> Bench {
    let folder = TempDir::new("ports");
    let kit = kit_in(&folder);
    let kit = Kit {
        shelves: Shelves {
            sounds: SoundGraphs::of_helper(kit.gpu.clone(), SoundChoices::default()),
            ..kit.shelves
        },
        ..kit
    };
    Bench::with(project, Some(kit), folder, settings())
}

/// Отсчёты готового файла: оба канала вперемежку.
fn samples(program: &Program, first: usize, frames: usize) -> Vec<f32> {
    let input = json!({ "first_frame": first, "frames": frames });
    let lease = program.lease("project.sound", input).unwrap();
    let bytes = program.bytes(&lease);
    program.ask(Request::Release { resource: lease.id });
    let samples = bytes.as_chunks::<4>().0.iter();
    samples.map(|own| f32::from_le_bytes(*own)).collect()
}

fn read(program: &Program, query: &str, input: Value) -> Result<Value, Refusal> {
    let page: Result<PageOf, Refusal> = program.read(query, input, None);
    page.map(|page| page.items)
}

#[track_caller]
fn assert_near(told: &Value, expected: f64, allowed: f64) {
    let told = told
        .as_f64()
        .unwrap_or_else(|| panic!("ждали числа: {told}"));
    assert!(
        (told - expected).abs() <= allowed,
        "{told} вместо {expected}"
    );
}

/// Громкость, пики и огибающая названного отрезка совпадают с тем, что вышло из самих отсчётов.
#[test]
fn a_piece_of_sound_is_measured_as_it_lies_in_the_file() {
    let project = tone_of(3);
    let track = project.tracks()[0].id().value();
    let bench = Bench::new(project);
    let program = bench.program("listener", &TO_HEAR);
    let input = json!({ "from": "0.5s", "to": "2.5s", "parts": 4 });
    let told = read(&program, "sound.measure", input).unwrap();
    let span = &told["span"];
    assert_eq!(
        *span,
        json!({
            "first_frame": 24_000, "end_frame": 120_000, "rate": 48_000,
            "channels": 2, "frames_in_part": 24_000,
        })
    );
    let own = samples(&program, RATE / 2, RATE * 2);
    let highest = |part: &[f32]| part.iter().fold(0.0f32, |most, own| most.max(own.abs()));
    let mut loudness = LoudnessMeter::new(AudioFormat {
        sample_rate: 48_000,
        channels: 2,
    });
    loudness.push(&own);
    assert_near(
        &told["integrated_lufs"],
        loudness.integrated().unwrap(),
        1e-6,
    );
    for side in told["peaks"].as_array().unwrap() {
        assert_near(side, highest(&own).into(), 1e-6);
    }
    let envelope = told["envelope"].as_array().unwrap();
    assert_eq!(envelope.len(), 4);
    for (part, told) in own.chunks(RATE).zip(envelope) {
        assert_near(told, highest(part).into(), 1e-6);
    }
    let true_peak = 10f64.powf(told["true_peak_db"].as_f64().unwrap() / 20.0);
    assert!(true_peak >= f64::from(highest(&own)) - 1e-6);
    assert_eq!(told["tracks"][0]["track"], format!("track:{track}"));
    assert_eq!(
        (&told["is_draft"], &told["lacking"]),
        (&json!(false), &json!([]))
    );

    // Тон 440 Гц громче всего в своей полосе.
    let bands = told["spectrum"].as_array().unwrap();
    let level = |band: &Value| band["level_db"].as_f64().unwrap_or(f64::NEG_INFINITY);
    let loudest = bands
        .iter()
        .max_by(|one, other| level(one).total_cmp(&level(other)))
        .unwrap();
    let own = loudest["from_hz"].as_f64().unwrap()..loudest["to_hz"].as_f64().unwrap();
    assert!(own.contains(&440.0), "{loudest}");
}

#[test]
fn a_wrong_piece_is_refused_with_its_reason() {
    let bench = Bench::new(tone_of(2));
    let program = bench.program("listener", &TO_HEAR);
    let why = |query: &str, from: &str, to: &str| {
        let refused = read(&program, query, json!({ "from": from, "to": to }));
        let refused = refused.unwrap_err();
        (
            reason(&refused).to_owned(),
            refused.field.unwrap_or_default(),
        )
    };
    let told = |reason: &str, field: &str| (reason.to_owned(), Box::<str>::from(field));
    assert_eq!(
        why("sound.measure", "9s", "10s"),
        told(reasons::MOMENT_OUTSIDE, "from")
    );
    assert_eq!(
        why("sound.measure", "0s", "9s"),
        told(reasons::SOUND_TOO_LONG, "to")
    );
    // Больше суток: отсчётов столько, что их число не влезает в четыре байта.
    assert_eq!(
        why("sound.measure", "0s", "100000s"),
        told(reasons::SOUND_TOO_LONG, "to")
    );
    let empty = told(operations::reasons::RANGE_EMPTY, "to");
    assert_eq!(why("sound.measure", "1s", "1s"), empty);
    assert_eq!(why("sound.events", "1s", "0.5s"), empty);
    let deaf = bench.program("deaf", &[Right::ReadProject, Right::ReadFrames]);
    for (query, input) in [
        ("sound.measure", json!({ "from": "0s", "to": "1s" })),
        ("sound.events", json!({})),
        ("sound.route", json!({ "clip": "clip:1" })),
    ] {
        let refused = read(&deaf, query, input).unwrap_err();
        assert_eq!(refused.code, RefusalCode::Forbidden, "{query}");
    }
}

/// Удар посчитала физика, и на нём отвечают два инструмента. Номер отсчёта — тот самый, с которого звук начинается в файле.
#[test]
fn a_collision_is_told_by_the_very_sample_it_sounds_on() {
    let project = opened(falling());
    let [body, drum, bell] =
        ["Ящик", "Барабан", "Капель"].map(|name| wire(clip_named(&project, name)));
    let bench = Bench::new(project);
    let program = bench.program("listener", &TO_HEAR);
    let told = read(&program, "sound.events", json!({})).unwrap();
    assert_eq!(
        (&told["rate"], &told["lacking"]),
        (&json!(48_000), &json!([]))
    );
    let events = told["events"].as_array().unwrap();
    assert_eq!(events.len(), 2, "{told:#}");
    let players: Vec<_> = events.iter().map(|own| own["played_by"].clone()).collect();
    assert!(players.contains(&json!(drum)) && players.contains(&json!(bell)));
    for event in events {
        assert_eq!(
            (&event["what"], &event["by"]),
            (&json!("strike"), &json!(body))
        );
        assert_eq!(event["number"], 0);
        assert_eq!(event["frame"], events[0]["frame"], "удар один");
    }
    let pitched = events.iter().find(|own| own["played_by"] == json!(bell));
    assert_eq!(pitched.unwrap()["pitch"], 60.0);

    let frame = usize::try_from(events[0]["frame"].as_u64().unwrap()).unwrap();
    let own = samples(&program, 0, frame + 480);
    let first = own.iter().position(|sample| *sample != 0.0).unwrap() / 2;
    assert!(
        (frame..frame + 4).contains(&first),
        "{first} вместо {frame}"
    );

    // Об одном предмете спрашивают его же именем, а о чужом времени не рассказывают.
    let of_body = read(&program, "sound.events", json!({ "clip": body })).unwrap();
    assert_eq!(of_body["events"], told["events"]);
    let later = json!({ "from": events[0]["at"], "to": "6s" });
    let same = read(&program, "sound.events", later).unwrap();
    assert_eq!(same["events"].as_array().unwrap().len(), 2, "край входит");
}

/// Колокольчик в темпе 120: ноты стоят на долях, и отсчёты их — точно на сетке.
fn melody() -> Project {
    opened(json!([
        {"op": "music.set_tempo", "input": {"tempo": 120}},
        {"op": "instrument.place", "as": "bell", "input": {"new": {
            "name": "Колокол", "sound": {"name": "bell"},
            "timeline": {"start": "1s", "end": "4s"},
            "plays": {"notes": {"notes": [
                {"from": "0q", "to": "1q", "pitch": 72},
                {"from": "1q", "to": "2q", "pitch": 76},
                {"from": "1q", "to": "2q", "pitch": 79, "strength": 0.5},
                {"from": "3q", "to": "4q", "pitch": 67}
            ]}}}}},
        {"op": "effect.add", "input": {"clip": {"$created": "bell"},
            "kind": {"named": {"name": "echo", "values": {"time": 0.2, "mix": 35}}}}}
    ]))
}

#[test]
fn every_note_is_told_in_samples_and_pages_do_not_tear_a_chord() {
    let project = melody();
    let bell = wire(clip_named(&project, "Колокол"));
    let bench = Bench::new(project);
    let program = bench.program("listener", &TO_HEAR);
    let told = read(&program, "sound.events", json!({})).unwrap();
    let events = told["events"].as_array().unwrap();
    let notes: Vec<_> = events
        .iter()
        .map(|own| {
            assert_eq!((&own["what"], &own["clip"]), (&json!("note"), &json!(bell)));
            let number = |field: &str| own[field].as_f64().unwrap();
            (number("frame"), number("let_go_frame"), number("pitch"))
        })
        .collect();
    assert_eq!(
        notes,
        [
            (48_000.0, 72_000.0, 72.0),
            (72_000.0, 96_000.0, 76.0),
            (72_000.0, 96_000.0, 79.0),
            (120_000.0, 144_000.0, 67.0)
        ]
    );
    assert_eq!(events[0]["at"], "1s");
    // По одному событию: созвучие приходит вместе, и ничего не теряется.
    let mut gathered = Vec::new();
    let mut from = 0i64;
    for _ in 0..10 {
        let input = json!({ "from": format!("{from}/48000s"), "most": 1 });
        let page = read(&program, "sound.events", input).unwrap();
        gathered.extend(page["events"].as_array().unwrap().clone());
        let Some(next) = page["next_from"].as_i64() else {
            break;
        };
        from = next;
    }
    assert_eq!(gathered, *events);
}

/// Путь настоящего графа на видеокарте: каждый проход читает байты, которые написал прежний, а границу звук переходит один раз.
#[test]
fn the_route_shows_the_very_buffers_of_the_card() {
    let project = melody();
    let bell = wire(clip_named(&project, "Колокол"));
    let bench = on_card(project);
    let program = bench.program("listener", &TO_HEAR);
    let told = read(&program, "sound.route", json!({ "clip": bell })).unwrap();
    assert_eq!(
        (&told["rate"], &told["played_by"]),
        (&json!(48_000), &json!(bell))
    );
    let graphs = told["graphs"].as_array().unwrap();
    assert_eq!(graphs.len(), 1, "эхо едет с колоколом одним графом");
    let graph = &graphs[0];
    assert_eq!(graph["counted_by"], "card");
    assert_eq!(graph["nodes"], json!(["bell", "echo"]));
    let passes = graph["passes"].as_array().unwrap();
    assert!(!passes.is_empty());
    let mut written: Vec<Value> = Vec::new();
    for pass in passes {
        for heard in pass["hears"].as_array().unwrap() {
            let is_input = heard["store"] == "host_input";
            assert!(
                is_input || written.contains(heard),
                "{heard} никто не писал: {told:#}"
            );
        }
        written.extend(pass["tells"].as_array().unwrap().clone());
        written.extend(pass["keeps"].as_array().unwrap().clone());
    }
    assert_eq!(graph["copies"]["to_processor"], 1);
    assert_eq!(
        graph["copies"]["from_processor"], 0,
        "входа у инструмента нет"
    );
    assert_eq!(
        written
            .iter()
            .filter(|own| own["store"] == "host_output")
            .count(),
        1
    );
}

/// Молчаливый клип графа не имеет, и это сказано, а не показано пустым ответом.
#[test]
fn a_silent_clip_has_no_route() {
    let project = opened(falling());
    let body = wire(clip_named(&project, "Ящик"));
    let bench = Bench::new(project);
    let program = bench.program("listener", &TO_HEAR);
    let refused = read(&program, "sound.route", json!({ "clip": body })).unwrap_err();
    assert_eq!(reason(&refused), reasons::SOUND_NOT_PLAYED);
    // Без видеокарты для звука считает процессор, и путь об этом говорит.
    let drum = bench.document();
    let drum = wire(clip_named(&drum, "Барабан"));
    let told = read(&program, "sound.route", json!({ "clip": drum })).unwrap();
    assert_eq!(told["graphs"][0]["counted_by"], "processor");
    assert_eq!(told["graphs"][0]["passes"], json!([]));
}

/// Физика сорвалась посреди падения: ударов дальше нет, и это сказано, а не выдано за тишину. Просьбу стоит повторить: во второй раз
/// расчёт удаётся.
#[test]
fn strikes_lost_with_the_physics_are_named_and_may_come_next_time() {
    let project = opened(falling_named(&on_purpose::once(10, "удары")));
    let drum = wire(clip_named(&project, "Барабан"));
    let bench = Bench::new(project);
    let program = bench.program("listener", &TO_HEAR);
    let first = read(&program, "sound.events", json!({ "clip": drum })).unwrap();
    assert_eq!(first["lacking"], json!(["strikes"]));
    assert_eq!(first["events"], json!([]));
    let next = read(&program, "sound.events", json!({ "clip": drum })).unwrap();
    assert_eq!(next["lacking"], json!([]));
    assert!(!next["events"].as_array().unwrap().is_empty());

    let bench = Bench::new(opened(falling_named(&on_purpose::named(10))));
    let program = bench.program("listener", &TO_HEAR);
    let piece = |if_lacking: &str| {
        let input = json!({ "from": "0s", "to": "2s", "if_lacking": if_lacking });
        read(&program, "sound.measure", input)
    };
    let refused = piece("refuse").unwrap_err();
    assert_eq!(reason(&refused), reasons::RESOURCE_LACKING);
    assert_eq!(refused.details["lacking"], json!(["strikes"]));
    let draft = piece("show").unwrap();
    assert_eq!(
        (&draft["is_draft"], &draft["lacking"]),
        (&json!(true), &json!(["strikes"]))
    );
}

/// Дорожку заглушили: её не слышно, поэтому нет ни событий, ни пути. Граф при этом в монтаже остаётся: выключают его плавно.
#[test]
fn a_muted_track_tells_neither_events_nor_a_route() {
    let project = melody();
    let bell = clip_named(&project, "Колокол");
    let mut tracks = project.tracks().iter();
    let track = tracks.find(|track| track.clip(bell).is_some()).unwrap();
    let mute = json!([{"op": "track.set_muted",
        "input": {"track": format!("track:{}", track.id().value()), "muted": true}}]);
    let bench = Bench::new(after(&project, mute));
    let program = bench.program("listener", &TO_HEAR);
    let told = read(&program, "sound.events", json!({})).unwrap();
    assert_eq!(told["events"], json!([]));
    let refused = read(&program, "sound.route", json!({ "clip": wire(bell) }));
    assert_eq!(reason(&refused.unwrap_err()), reasons::SOUND_NOT_PLAYED);
}

/// Колокол разрезали: вторую половину играет граф первой. А если вторая выключена, над её местом ещё звенит первая, но это не путь второй.
#[test]
fn a_route_belongs_to_the_clip_that_was_asked_about() {
    let whole = melody();
    let first = clip_named(&whole, "Колокол");
    let cut = json!([{"op": "clip.split", "input": {"clips": [wire(first)], "at": "3s"}}]);
    let cut = after(&whole, cut);
    let mut halves = cut.track_of_clip(first).unwrap().clips().iter();
    let second = halves.find(|clip| clip.id() != first).unwrap().id();
    let route = |project: Project| {
        let bench = Bench::new(project);
        let program = bench.program("listener", &TO_HEAR);
        read(&program, "sound.route", json!({ "clip": wire(second) }))
    };
    let turned_off = json!([{"op": "clip.set_enabled",
        "input": {"clips": [wire(second)], "enabled": false}}]);
    let turned_off = after(&cut, turned_off);
    assert_eq!(route(cut).unwrap()["played_by"], json!(wire(first)));
    let alone = route(turned_off).unwrap_err();
    assert_eq!(reason(&alone), reasons::SOUND_NOT_PLAYED);
}

/// Тон начинается ровно там, где отрезок кончился. Лимитер его уже прочитал, но просили не о нём: в отрезке тишина.
#[test]
fn a_peak_after_the_piece_is_not_counted() {
    let tone = tone_of(2);
    let track = &tone.tracks()[0];
    let later = json!([{"op": "clip.move", "input": {"clip": wire(track.clips()[0].id()),
        "start": "1s", "to": format!("track:{}", track.id().value())}}]);
    let bench = Bench::new(after(&tone, later));
    let program = bench.program("listener", &TO_HEAR);
    let peaks = |from: &str, to: &str| {
        let told = read(&program, "sound.measure", json!({ "from": from, "to": to })).unwrap();
        let of_track = told["tracks"][0]["peaks"].clone();
        (told["peaks"].clone(), of_track)
    };
    let (whole, of_track) = peaks("0.5s", "1s");
    assert_eq!(whole, json!([0.0, 0.0]));
    assert!(
        of_track.is_null() || of_track == json!([0.0, 0.0]),
        "{of_track}"
    );
    let (whole, of_track) = peaks("1s", "1.5s");
    assert_eq!(whole, of_track);
    assert!(whole[0].as_f64() > Some(0.05), "{whole}");
}
