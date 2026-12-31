//! Мастерская настоящими процессами: служба без окна и несколько программ, каждая со своим подключением по локальному каналу.
//! Человек режет дорожку, А красит клип, Б собирает три варианта, В читает телеметрию и кадры — всё разом. Потом намеренный
//! спор и обрыв связи посреди принятия, повтор, сохранение и открытие заново.
//!
//! То же самое в одном процессе, с подставными портами и остановкой часов, — `crates/kernel/tests/workshop.rs`. Здесь всё
//! настоящее: ядро службы, движок на карте этого запуска, канал и файл.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod service;

use client::{
    Client, Dial, Entrance, Line, Local, News, Return, Settings,
    line::Incoming,
    protocol::{
        AcceptWork, Choice, CompareVariants, EditMode, MakeVariant, Pick, Place, Receipt, Refusal,
        Revision, ServerMessage, Side, Unit, VariantId,
    },
};
use document::{
    model::{
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::{ClipSpec, MediaPlace, NewTrackPlace, Project, Speed, TrackKind},
        shape::{Shape, ShapeKind},
        time::{Time, TimeRange},
    },
    project_file::{AtomicProjectWriter, save_document},
    test_support::DirectEdits as _,
};
use media_engine::test_support::media;
use serde_json::{Value, json};
use service::*;
use std::{
    io,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

const MAIN: VariantId = VariantId(1);
/// Сколько шагов делает каждый из троих.
const STEPS: u32 = 8;
/// Прозрачность после шага покраски: каждый шаг темнее прежнего.
fn painted(step: u32) -> f64 {
    f64::from(100 - 6 * step)
}

/// Клипы мастерской: чего режут, что красят и что крутят в вариантах.
struct Clips {
    cut: String,
    paint: String,
    turn: String,
}

/// Две секунды тона, белый прямоугольник посередине и эллипс в стороне: видеофайлов нет, поэтому рисует любая карта.
fn film(machine: &Machine) -> (PathBuf, Clips) {
    let tone = media(
        "workshop-tone.wav",
        "-f lavfi -i sine=frequency=330:duration=2:sample_rate=48000 -c:a pcm_s16le",
    );
    let range = TimeRange::new(Time::ZERO, Time::try_from_secs_f64(2.0).unwrap()).unwrap();
    let mut project = Project::new(Default::default());
    let mut shape = |name: &str, kind| {
        let track = project.add_track(TrackKind::Text, name);
        let spec = ClipSpec::shape(Shape::new(kind), range);
        format!("clip:{}", project.add_clip(track, spec).unwrap().value())
    };
    let paint = shape("T1", ShapeKind::Rectangle);
    let turn = shape("T2", ShapeKind::Ellipse);
    let streams = MediaStreams::only(MediaKind::Audio);
    let source =
        MediaSourceSpec::new("tone.wav", streams, range.end()).with_path(tone.to_str().unwrap());
    let source = project.add_source(source).unwrap();
    let sound = ClipSpec::media("tone.wav", source, range, Time::ZERO, Speed::NORMAL)
        .with_stream(MediaKind::Audio);
    let below = MediaPlace::NewTrack(NewTrackPlace::Bottom);
    project.insert_media(sound, below).unwrap();
    let cut = project
        .tracks()
        .iter()
        .flat_map(|track| track.clips())
        .find(|clip| clip.stream() == MediaKind::Audio)
        .unwrap();
    let cut = format!("clip:{}", cut.id().value());
    let path = machine.0.file("workshop.fcreator");
    save_document(&project, &path, &AtomicProjectWriter::new()).unwrap();
    (path, Clips { cut, paint, turn })
}

fn main_place() -> Place {
    Place::root(MAIN)
}

fn variant_revision(client: &Client, variant: VariantId) -> u64 {
    let variants = client.variants().unwrap();
    let own = variants.iter().find(|own| own.id == variant);
    own.expect("ветка на месте").revision.0
}

/// Ставит правку, пока та не пройдёт: чужая работа рядом отодвигает документ, но не мешает.
fn until_done(client: &Client, variant: VariantId, op: &str, input: &Value) -> Receipt {
    let deadline = Instant::now() + PATIENCE;
    loop {
        let revision = client::protocol::Revision(variant_revision(client, variant));
        let edit = client.edit(Place::root(variant), revision);
        match edit.command(op, input.clone()).send() {
            Ok(receipt) => return receipt,
            Err(error)
                if error.refusal().is_some_and(Refusal::may_retry) && Instant::now() < deadline => {
            }
            Err(error) => panic!("{op} {input}: {error:?}"),
        }
    }
}

fn look(client: &Client, variant: VariantId, clip: &str) -> Value {
    let input = json!({ "object": clip });
    let mut pages = client.pages("object.get", input, Place::root(variant));
    pages.next().unwrap().unwrap().items["look"].clone()
}

fn turned(clip: &str, angle: f64) -> Value {
    json!({ "clip": clip, "look": { "rotation": angle } })
}

/// Яркость точки посередине кадра: там только красящийся прямоугольник.
fn brightness(client: &Client, variant: VariantId) -> (u64, u8) {
    let size = json!({ "width": 320, "height": 180 });
    let input = json!({ "at": "0.5s", "within": size });
    let picture = client.picture(input, Place::root(variant)).unwrap();
    assert!(!picture.lease.is_draft, "{:?}", picture.lease.lacking);
    let middle = (picture.height / 2 * picture.width + picture.width / 2) as usize * 4;
    (picture.lease.revision.0, picture.pixels[middle])
}

/// Что увидел тот, кто только смотрит.
#[derive(Default)]
struct Watched {
    /// Версия главной и яркость кадра на ней.
    frames: Vec<(u64, u8)>,
    branch_frames: usize,
    telemetry_reads: usize,
}

/// Читает кадры и чёрный ящик, пока идёт чужая работа, и ещё раз после неё. Чтение не должно мешать правкам, а видеть
/// оно обязано согласованное.
fn watch(client: &Client, is_over: &AtomicBool, seen: &AtomicU64) -> Watched {
    let mut watched = Watched::default();
    loop {
        let is_last = is_over.load(Ordering::SeqCst);
        let (revision, level) = brightness(client, MAIN);
        watched.frames.push((revision, level));
        seen.fetch_max(revision, Ordering::SeqCst);
        for reading in ["diagnostics.status", "diagnostics.journal"] {
            let input = match reading {
                "diagnostics.journal" => json!({ "seconds": 60 }),
                _ => json!({}),
            };
            let page = client.pages(reading, input, main_place()).next();
            let items = page.unwrap().unwrap().items;
            assert!(!items.is_null(), "{reading}");
            if reading == "diagnostics.journal" {
                assert!(items.to_string().contains("clients.joined"), "{items}");
            }
            watched.telemetry_reads += 1;
        }
        for variant in client.variants().unwrap() {
            if variant.parent.is_some() {
                // Сравнение не ждёт правок и не мешает им, что бы вокруг ни делали.
                client
                    .compare_variants(variant.id, &CompareVariants::default())
                    .unwrap();
                brightness(client, variant.id);
                watched.branch_frames += 1;
            }
        }
        if is_last {
            return watched;
        }
    }
}

/// Связь, которая рвётся на первом же итоге действия: принятие дошло и выполнено, а ответ пропал.
struct LosesTheAnswer {
    incoming: Box<dyn Incoming>,
    is_due: Arc<AtomicBool>,
}

impl Incoming for LosesTheAnswer {
    fn receive(&mut self) -> io::Result<Option<ServerMessage>> {
        let message = self.incoming.receive()?;
        let is_answer = matches!(message, Some(ServerMessage::Done { .. }));
        if is_answer && self.is_due.swap(false, Ordering::SeqCst) {
            return Err(io::ErrorKind::ConnectionReset.into());
        }
        Ok(message)
    }
}

/// Судья: тот же клиент, что и остальные, но следующий ответ на действие до него не дойдёт.
fn judge(service: &Service, (name, secret): &(String, String), is_due: &Arc<AtomicBool>) -> Client {
    let entrance = Entrance::knock(name, secret).unwrap();
    let address = Local::at(&service.address);
    let is_due = Arc::clone(is_due);
    let dial = move || {
        address.dial().map(|line| Line {
            incoming: Box::new(LosesTheAnswer {
                incoming: line.incoming,
                is_due: Arc::clone(&is_due),
            }),
            ..line
        })
    };
    let settings = Settings {
        // Оборванную связь возвращают: без этого повтора не будет.
        reconnect_for: PATIENCE,
        ..settings()
    };
    Client::connect(dial, entrance, settings).unwrap()
}

/// Три программы разом правят главную и три ветки, а четвёртая читает кадры и телеметрию.
#[test]
fn a_person_and_three_programs_work_at_once_and_nothing_is_lost() {
    let machine = Machine::new("serve-workshop");
    let (path, clips) = film(&machine);
    let human = machine.connector(&["--level", "edit"]);
    let painter = machine.connector(&["--level", "edit"]);
    let builder = machine.connector(&["--level", "suggest"]);
    let watcher = machine.connector(&["--level", "watch", "--diagnostics"]);
    let trusted = machine.connector(&["--level", "edit"]);
    let service = machine.serve_on_a_card(Some(&path));
    let connect = |pass| service.connect(pass).unwrap();
    let (human, painter) = (connect(&human), connect(&painter));
    let (builder, watcher) = (connect(&builder), connect(&watcher));

    // Эллипс в стороне, чтобы середина кадра принадлежала одному прямоугольнику. Ветки растут уже от этого.
    let aside = json!({ "clip": clips.turn, "look": { "position_x": -700.0, "scale": 30.0 } });
    until_done(&human, MAIN, "clip.set_look", &aside);
    let versions = ["calm", "bright", "wild"].map(|name| {
        let wanted = MakeVariant {
            name: name.to_owned(),
            parent: MAIN,
            at: None,
        };
        builder.make_variant(&wanted).unwrap().id
    });
    let (start, first_level) = brightness(&watcher, MAIN);
    assert!(first_level > 250, "{first_level}");

    let (is_over, seen) = (AtomicBool::new(false), AtomicU64::new(0));
    let (cuts, paints, watched) = std::thread::scope(|threads| {
        let watching = threads.spawn(|| watch(&watcher, &is_over, &seen));
        let cutting = threads.spawn(|| {
            let mut cuts = Vec::new();
            for step in 1..=STEPS {
                let at = format!("{:.1}s", 1.9 - f64::from(step) * 0.1);
                let input = json!({ "clips": [clips.cut], "at": at });
                cuts.push(until_done(&human, MAIN, "clip.split", &input).revision.0);
                if step == STEPS / 2 {
                    // Дальше режут не раньше, чем смотрящий увидел эту версию: так он точно читал посреди работы.
                    let deadline = Instant::now() + PATIENCE;
                    while seen.load(Ordering::SeqCst) < cuts[cuts.len() - 1] {
                        assert!(Instant::now() < deadline, "смотрящий не успевает");
                        std::thread::sleep(Duration::from_millis(5));
                    }
                }
            }
            cuts
        });
        let painting = threads.spawn(|| {
            let mut paints = Vec::new();
            for step in 1..=STEPS {
                let look = json!({ "opacity": painted(step) });
                let input = json!({ "clip": clips.paint, "look": look });
                paints.push(
                    until_done(&painter, MAIN, "clip.set_look", &input)
                        .revision
                        .0,
                );
            }
            let kind = json!({ "named": { "name": "gaussian_blur", "values": { "radius": 4.0 } } });
            let input = json!({ "clip": clips.paint, "kind": kind });
            until_done(&painter, MAIN, "effect.add", &input);
            paints
        });
        let building: Vec<_> = versions
            .into_iter()
            .enumerate()
            .map(|(number, variant)| {
                let (builder, clip) = (&builder, &clips.turn);
                threads.spawn(move || {
                    for step in 1..=STEPS {
                        let angle = f64::from(step) + 100.0 * number as f64;
                        until_done(builder, variant, "clip.set_look", &turned(clip, angle));
                    }
                })
            })
            .collect();
        let cuts = cutting.join().unwrap();
        let paints = painting.join().unwrap();
        for hand in building {
            hand.join().unwrap();
        }
        is_over.store(true, Ordering::SeqCst);
        (cuts, paints, watching.join().unwrap())
    });

    // Каждый сделал своё и не задел соседа: разрезы на месте, клип докрашен, а в каждой ветке свой угол.
    let tracks = json!({ "kind": "media" });
    let pieces: usize = human
        .pages("clip.list", tracks, main_place())
        .map(|page| page.unwrap().items.as_array().unwrap().len())
        .sum();
    assert_eq!(pieces, STEPS as usize + 1, "{cuts:?}");
    assert_eq!(
        look(&human, MAIN, &clips.paint)["opacity"],
        json!(painted(STEPS))
    );
    for (number, variant) in versions.into_iter().enumerate() {
        let angle = look(&human, variant, &clips.turn)["rotation"].clone();
        assert_eq!(angle, json!(f64::from(STEPS) + 100.0 * number as f64));
    }

    // Смотрящий читал и посреди работы, и ветки, и каждый кадр показывал ровно документ своей версии: яркость зависит
    // только от числа покрасок, вышедших к этой версии.
    assert!(watched.telemetry_reads >= 2 && watched.branch_frames > 0);
    let last = watched.frames.last().unwrap();
    assert!(watched.frames.iter().any(|(revision, _)| *revision > start));
    assert!(last.1 < first_level - 20, "{:?}", watched.frames);
    let mut levels = std::collections::BTreeMap::new();
    for (revision, level) in &watched.frames {
        let step = paints.iter().filter(|painted| *painted <= revision).count();
        let kept = *levels.entry(step).or_insert(*level);
        assert_eq!(kept, *level, "версия {revision}: {:?}", watched.frames);
    }
    let in_order: Vec<_> = levels.values().copied().collect();
    assert!(
        in_order.windows(2).all(|pair| pair[1] < pair[0]),
        "{levels:?}"
    );

    // Намеренный спор: человек и второй вариант повернули один клип.
    let [_, bright, _] = versions;
    until_done(&human, MAIN, "clip.set_look", &turned(&clips.turn, 7.0));
    let fade = json!({ "clip": clips.turn, "look": { "opacity": 55.0 } });
    until_done(&builder, bright, "clip.set_look", &fade);
    let everything = AcceptWork {
        from: bright,
        into: None,
        at: Revision(variant_revision(&human, bright)),
        choice: Choice::Everything,
        prevails: Vec::new(),
        into_at: None,
        mode: EditMode::Apply,
        label: None,
    };
    // Тот, кому принимать не доверили, и не примет; тот, кому доверили, увидит, что с чем спорит.
    let before = variant_revision(&human, MAIN);
    builder.accept_work(&everything).unwrap_err();
    let held = human.accept_work(&everything).unwrap_err();
    let held = held.refusal().expect("отказ ядра");
    let [dispute] = held.conflicts.as_slice() else {
        panic!("{held:?}");
    };
    assert_eq!(dispute.object.to_string(), clips.turn);
    assert_eq!(dispute.current, Some(json!({ "look.rotation": 7.0 })));
    assert_eq!(dispute.proposed, Some(json!({ "look.rotation": 108.0 })));
    assert_eq!(dispute.changed.as_ref().unwrap().by, Some(human.id()));
    assert_eq!(variant_revision(&human, MAIN), before, "отказ не правит");

    // Принимает всё, кроме спорного, а связь рвётся на ответе: программа возвращается и повторяет тем же ключом.
    let is_due = Arc::new(AtomicBool::new(false));
    let judge = judge(&service, &trusted, &is_due);
    let rotation = Pick::Part(Unit {
        object: clips.turn.parse().unwrap(),
        place: Place::root(bright),
        part: Some("look.rotation".to_owned()),
    });
    let work = AcceptWork {
        choice: Choice::Except(vec![rotation]),
        ..everything
    };
    is_due.store(true, Ordering::SeqCst);
    let id = judge.id();
    let taken = judge.accept_work(&work).unwrap();
    assert!(!is_due.load(Ordering::SeqCst), "ответ не терялся");
    assert!(taken.receipt.repeated, "{taken:?}");
    assert_eq!(judge.id(), id, "клиент на своём месте");
    let back = judge.next_news(PATIENCE).unwrap();
    assert_eq!(back, Some(News::Back(Return::SamePlace)));
    assert_eq!(
        variant_revision(&human, MAIN),
        taken.receipt.revision.0,
        "один раз"
    );
    let applied: Vec<_> = human.past_of(MAIN).unwrap();
    let from_bright = applied
        .iter()
        .filter(|edit| edit.from_variant == Some(bright))
        .count();
    assert_eq!(from_bright, 1, "{applied:?}");
    // Ручная правка цела, а бесспорное принято.
    let turned_by_hand = look(&human, MAIN, &clips.turn);
    assert_eq!(turned_by_hand["rotation"], json!(7.0));
    assert_eq!(turned_by_hand["opacity"], json!(55.0));
    let dispute_left = |client: &Client| {
        let compared = client.compare_variants(bright, &CompareVariants::default());
        let found = compared.unwrap().differences;
        assert_eq!(found[0].side, Side::Dispute, "{found:?}");
        found.len()
    };
    let left = dispute_left(&human);

    // Всё это переживает файл: служба сохраняет и открывает заново.
    human.act("project.save", json!({})).unwrap();
    drop((human, painter, builder, watcher, judge));
    assert!(service.stop().status.success());
    let again = machine.serve_on_a_card(Some(&path));
    let reader = machine.connector(&["--level", "watch"]);
    let reader = again.connect(&reader).unwrap();
    let variants = reader.variants().unwrap();
    let names: Vec<_> = variants.iter().filter_map(|own| own.name.clone()).collect();
    assert_eq!(names, ["calm", "bright", "wild"]);
    assert_eq!(dispute_left(&reader), left);
    assert_eq!(look(&reader, MAIN, &clips.turn)["rotation"], json!(7.0));
    assert_eq!(look(&reader, bright, &clips.turn)["rotation"], json!(108.0));
}
