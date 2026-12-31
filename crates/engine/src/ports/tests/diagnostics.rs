//! Чтение чёрного ящика чужой программой: свои права, страницы и честное «не знаю».
use super::*;
use crate::{
    black_box::BlackBox,
    model::{
        knowledge::Knowledge,
        time::{Time, TimeRange},
    },
    music_tests::{after, clip_named, falling_named, opened, wire},
    plan::PlaybackPlan,
    solids::{SolidsWorks, Stock, on_purpose},
};
use recorder::Settings as RecorderSettings;
use trace::{FrameId, Label, Recorder, Subsystem};

static WRITER: Label = Label::thread(Subsystem::Tools, "test.ports");

const TELEMETRY: [Right; 1] = [Right::ReadTelemetry];
const DEEP: [Right; 2] = [Right::ReadTelemetry, Right::ReadDeep];

/// Стол, у которого в журнале лежит опоздавший кадр.
fn with_a_late_frame() -> (Bench, BlackBox, FrameId) {
    let bench = Bench::without_card(counting_film());
    let mut settings = RecorderSettings::default();
    settings.triggers.after = Duration::ZERO;
    let journal = Recorder::new(settings.rings()).unwrap();
    let black_box = BlackBox::on(journal.clone(), settings);
    let writer = journal.writer(&WRITER).unwrap();
    let frame = FrameId::fresh();
    let late = trace::Value::duration(Duration::from_millis(400));
    writer
        .event(&media_engine::journal::LATE)
        .about(frame)
        .value(late)
        .send();
    bench.diagnostics.follow(&black_box);
    let deadline = Instant::now() + PATIENCE;
    let is_pinned = || !black_box.status().unwrap().fragments.is_empty();
    while !is_pinned() {
        assert!(Instant::now() < deadline, "беду не заметили");
        std::thread::sleep(Duration::from_millis(5));
    }
    (bench, black_box, frame)
}

#[test]
fn incidents_and_their_report_are_read_by_a_program() {
    let (bench, _black_box, frame) = with_a_late_frame();
    let program = bench.program("doctor", &DEEP);
    let deadline = Instant::now() + PATIENCE;
    // Время после беды выходит почти сразу, но выйти оно должно.
    let incident = loop {
        let page = program
            .read("diagnostics.incidents", json!({}), None)
            .unwrap();
        let own = page.items[0].clone();
        if own["state"] == "ready" {
            break own;
        }
        assert!(Instant::now() < deadline, "{own}");
        std::thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(incident["happening"]["what"], "late_frame");
    assert_eq!(incident["happening"]["by_ms"], 400.0);
    let id = &incident["id"];
    let report = program
        .read("diagnostics.report", json!({ "incident": id }), None)
        .unwrap()
        .items;
    assert_eq!(report["incident"]["id"], *id);
    assert_eq!(
        report["explanation"]["about"],
        trace::Id::from(frame).to_string()
    );
    let gone = json!({ "incident": 9_999 });
    let gone = program.read("diagnostics.report", gone, None).unwrap_err();
    assert_eq!(reason(&gone), reasons::INCIDENT_GONE);

    let status = program
        .read("diagnostics.status", json!({}), None)
        .unwrap()
        .items;
    assert_eq!(status["is_recording"], true);
    assert!(status["memory"]["records"].as_u64().unwrap() > 0);
    assert!(status["disk"].get("folder").is_none(), "путь — личное");
}

#[test]
fn the_journal_comes_in_pages_and_says_whether_it_is_whole() {
    let (bench, _black_box, frame) = with_a_late_frame();
    let program = bench.program("doctor", &DEEP);
    let about = json!({ "about": trace::Id::from(frame).to_string() });
    let answer = program.read("diagnostics.journal", about, None).unwrap();
    assert_eq!(answer.items["matched"], 1);
    assert_eq!(
        answer.items["rows"][0]["entry"]["name"],
        "playback.frame.late"
    );
    assert!(answer.items["is_complete"].is_boolean());
    // По одной записи на странице собирается то же, что и одной страницей.
    let whole = program
        .read("diagnostics.journal", json!({}), None)
        .unwrap()
        .items;
    let count = whole["rows"].as_array().unwrap().len();
    let mut rows = Vec::new();
    let mut after = None;
    while rows.len() < count {
        let page = Some(Page { most: 1, after });
        let answer = program
            .read("diagnostics.journal", json!({}), page)
            .unwrap();
        rows.extend(answer.items["rows"].as_array().unwrap().clone());
        after = answer.next;
        if after.is_none() {
            break;
        }
    }
    assert_eq!(rows, *whole["rows"].as_array().unwrap());

    let explained = json!({ "about": trace::Id::from(frame).to_string() });
    let explained = program.read("diagnostics.explain", explained, None);
    assert!(explained.unwrap().items["is_certain"].is_boolean());
}

/// Числа открывает одно право, записи — другое.
#[test]
fn records_need_a_deeper_right_than_numbers() {
    let (bench, _black_box, _) = with_a_late_frame();
    let program = bench.program("panel", &TELEMETRY);
    assert!(program.read("diagnostics.status", json!({}), None).is_ok());
    assert!(program.read("engine.cache", json!({}), None).is_ok());
    for (query, input) in [
        ("diagnostics.journal", json!({})),
        ("diagnostics.report", json!({ "incident": 1 })),
        ("diagnostics.explain", json!({ "about": "frame:1" })),
    ] {
        let refused = program.read(query, input, None).unwrap_err();
        assert_eq!(refused.code, RefusalCode::Forbidden, "{query}");
    }
    let nobody = bench.program("nobody", &[Right::ReadProject]);
    let refused = nobody.read("diagnostics.status", json!({}), None);
    assert_eq!(refused.unwrap_err().code, RefusalCode::Forbidden);
}

/// Пока считали ответ, документ ушёл вперёд. Версия в ответе — та, по которой проверили права, а не та, что вышла позже.
#[test]
fn physics_is_told_of_the_version_the_rights_were_checked_for() {
    let bench = Bench::without_card(drawn_film());
    let program = bench.program("doctor", &DEEP);
    let frozen = bench
        .host
        .frozen(bench.host.project_turn(), VariantId(1))
        .unwrap();
    let seen = frozen.revision;
    let editor = bench.program("editor", &[Right::ReadProject, Right::EditDirectly]);
    editor.edit("mark", "marker.add", json!({ "at": "2s" }));
    let told = bench.diagnostics.read(&ReadingAsked {
        client: ClientId(1),
        query: "engine.physics",
        content: operations::Content::Shown,
        input: &json!({}),
        page: None,
        frozen,
    });
    assert_eq!(told.unwrap().items["revision"], json!(seen));
    let now = program.read("engine.physics", json!({}), None).unwrap();
    assert_eq!(now.items["revision"], json!(now.revision));
    assert_ne!(now.revision, seen);
}

/// Окно рассказало ядру о посчитанном мире. Программа одним чтением узнаёт, что взято готовым и чей силуэт изменился.
#[test]
fn a_count_tells_what_it_kept_and_whose_silhouette_changed() {
    let project = opened(json!([
        {"op": "clip.connect", "as": "load", "input": {"new": {
            "name": "Ящик", "content": {"shape": {"kind": "rectangle"}},
            "timeline": {"start": "0s", "end": "1s"}, "look": {"position_y": -400}}}},
        {"op": "physics.add", "input": {
            "clip": {"$created": "load"}, "physics": {"values": {"acts": "solid"}}}},
        {"op": "clip.connect", "as": "floor", "input": {"new": {
            "name": "Пол", "content": {"shape": {"kind": "rectangle"}},
            "timeline": {"start": "0s", "end": "1s"}, "look": {"position_y": 400}}}},
        {"op": "physics.add", "input": {
            "clip": {"$created": "floor"}, "physics": {"values": {"acts": "obstacle"}}}}
    ]));
    let floor = wire(clip_named(&project, "Пол"));
    let works = SolidsWorks::new(media_engine::test_support::gpu(), Arc::new(|| {})).unwrap();
    let told = |project: &Project| {
        let told = physics_of(&works, project);
        assert_eq!(told["broken"], Value::Null);
        (told["basis"].clone(), told["readiness"]["ends_s"].clone())
    };
    assert_eq!(told(&project).0["because"], "first_time");
    let edited = |values: Value| {
        let input = json!({ "clip": floor, "values": values });
        after(&project, json!([{ "op": "shape.set", "input": input }]))
    };
    let red = json!({ "fill_color": { "color": [1.0, 0.0, 0.0, 1.0] } });
    let (basis, end) = told(&edited(red));
    assert_eq!(
        basis,
        json!({
            "because": "nothing_changed_for_physics", "kept_until_s": end,
            "reshaped": [], "edited": [floor],
        })
    );
    assert_eq!(
        told(&edited(json!({ "width": 900.0 }))).0,
        json!({
            "because": "bodies_changed", "kept_until_s": null,
            "reshaped": [floor], "edited": [floor],
        })
    );
}

/// Расчёт сорвался: в просмотре предметы стоят, и с какого мига, сказано.
#[test]
fn a_broken_count_says_from_when_things_stand_still() {
    let works = SolidsWorks::new(media_engine::test_support::gpu(), Arc::new(|| {})).unwrap();
    let told = physics_of(&works, &opened(falling_named(&on_purpose::named(30))));
    let broken = &told["broken"];
    // Шесть секунд падения, сбой на половине первой: шаги считают порциями, и последняя могла её перешагнуть.
    let from = broken["from_s"].as_f64().unwrap();
    assert!((0.5..2.0).contains(&from), "{told:#}");
    assert_eq!(broken["to_s"], told["readiness"]["ends_s"]);
}

/// Окно досчитало физику проекта и рассказало о ней ядру, а программа спросила.
fn physics_of(works: &SolidsWorks, project: &Project) -> Value {
    let bench = Bench::without_card(project.clone());
    let knowledge = Knowledge::default();
    let plan = PlaybackPlan::snapshot_with(project, &knowledge, Some(works.maker(stock())));
    let plan = plan.unwrap();
    let bodies = plan.bodies().unwrap();
    let first = project.clips_everywhere().next().unwrap().id();
    // Удары ждут весь расчёт: спрашивают после него.
    bodies.strikes_of(first, TimeRange::new(Time::ZERO, plan.duration()).unwrap());
    let turn = bench.host.project_turn();
    let mut frozen = bench.host.frozen(turn, VariantId(1)).unwrap();
    frozen.knowledge = knowledge.with_bodies(project, Some(bodies.unhurried()));
    let told = bench.diagnostics.read(&ReadingAsked {
        client: ClientId(1),
        query: "engine.physics",
        content: operations::Content::Shown,
        input: &json!({}),
        page: None,
        frozen,
    });
    told.unwrap().items
}

fn stock() -> Stock {
    Stock {
        offline: Default::default(),
        shelves: crate::shelves::Shelves::within("/nonexistent"),
        permits: Default::default(),
        purpose: crate::plan::Purpose::Final,
    }
}

#[test]
fn a_black_box_that_is_off_says_so() {
    let bench = Bench::without_card(counting_film());
    let program = bench.program("doctor", &DEEP);
    let why = |query: &str| {
        let refused = program.read(query, json!({}), None).unwrap_err();
        reason(&refused).to_owned()
    };
    assert_eq!(why("diagnostics.status"), reasons::RECORDING_OFF);
    assert_eq!(why("diagnostics.incidents"), reasons::RECORDING_OFF);
    assert_eq!(why("engine.memory"), reasons::CARD_NOT_OPENED);
    // Ушедший вместе с программой чёрный ящик — то же самое, а не падение.
    let mut settings = RecorderSettings::default();
    settings.triggers.after = Duration::ZERO;
    let journal = Recorder::new(settings.rings()).unwrap();
    let black_box = BlackBox::on(journal, settings);
    bench.diagnostics.follow(&black_box);
    assert!(program.read("diagnostics.status", json!({}), None).is_ok());
    drop(black_box);
    assert_eq!(why("diagnostics.status"), reasons::RECORDING_OFF);
}

#[test]
fn a_wrong_question_names_what_is_wrong() {
    let (bench, _black_box, _) = with_a_late_frame();
    let program = bench.program("doctor", &DEEP);
    let field = |query: &str, input: Value| {
        let refused = program.read(query, input, None).unwrap_err();
        assert_eq!(refused.code, RefusalCode::Malformed);
        refused.field.map(String::from).unwrap_or_default()
    };
    let journal = "diagnostics.journal";
    assert_eq!(field(journal, json!({ "about": "кадр" })), "about");
    assert_eq!(field(journal, json!({ "depth": "all" })), "depth");
    assert_eq!(
        field(journal, json!({ "subsystems": ["egui"] })),
        "subsystems"
    );
    let both = json!({ "seconds": 5, "incident": 1 });
    assert_eq!(field(journal, both), "incident");
}

#[test]
fn the_engine_tells_its_memory_cache_and_physics() {
    let bench = Bench::new(counting_film());
    let program = bench.program("panel", &TELEMETRY);
    let read = |query: &str| program.read(query, json!({}), None).unwrap().items;
    let memory = read("engine.memory");
    assert!(memory["used_bytes"]["picture"].is_u64(), "{memory}");
    assert!(read("engine.cache")["bytes"].is_object());
    // Падать здесь нечему, и расчёта нет.
    let physics = read("engine.physics");
    assert_eq!(physics["is_counted_here"], false);
    assert_eq!(physics["revision"], bench.host.revision().0);
}

/// Ждёт, пока в журнале появится запись с этим именем, и отдаёт страницу журнала с такими записями.
pub(super) fn wait_for_rows(program: &Program, name: &str) -> Value {
    let deadline = Instant::now() + PATIENCE;
    loop {
        let input = json!({ "seconds": 60, "names": [name] });
        let page = program.read("diagnostics.journal", input, None);
        let page = page.unwrap().items;
        if !page["rows"].as_array().unwrap().is_empty() {
            return page;
        }
        assert!(Instant::now() < deadline, "записи «{name}» нет: {page}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Набранный человеком текст не уходит сам ни в журнал, ни в отчёт: только если он отметил содержимое.
#[test]
fn typed_text_stays_out_of_the_journal_and_the_report() {
    const SECRET: &str = "zebra says hello";
    let mut project = Project::new(Default::default());
    let track = project.add_track(TrackKind::Text, "titles");
    let range = TimeRange::new(Time::ZERO, seconds(4.0)).unwrap();
    let title = ClipSpec::text("title", "before", range);
    project.add_clip(track, title).unwrap();
    let bench = Bench::without_card(project);
    let mut settings = RecorderSettings::default();
    settings.triggers.after = Duration::ZERO;
    let journal = crate::journal::heard::journal().clone();
    let black_box = BlackBox::on(journal.clone(), settings);
    black_box.watch_project(&bench.host);
    bench.diagnostics.follow(&black_box);
    let owner = bench.owner();
    let clip = bench.document().tracks()[0].clips()[0].id().value();
    let clip = format!("clip:{clip}");
    owner.edit(
        "type",
        "title.write",
        json!({ "clip": clip, "text": SECRET }),
    );
    let writer = journal.writer(&WRITER).unwrap();
    let late = trace::Value::duration(Duration::from_millis(400));
    writer
        .event(&media_engine::journal::LATE)
        .about(FrameId::fresh())
        .value(late)
        .send();

    // Правка в журнале есть, а её слов нет.
    let rows = wait_for_rows(&owner, "commands.applied");
    assert!(!rows.to_string().contains("zebra"), "{rows}");

    let deadline = Instant::now() + PATIENCE;
    let incident = loop {
        let fragments = black_box.status().unwrap().fragments;
        let ready = fragments
            .iter()
            .rfind(|own| own.state == recorder::FragmentState::Ready);
        if let Some(own) = ready {
            break own.id;
        }
        assert!(Instant::now() < deadline, "беду не закрепили");
        std::thread::sleep(Duration::from_millis(5));
    };
    let folder = crate::test_support::TempDir::new("typed-text");
    let saved = |draft: &crate::black_box::ReportDraft, name: &str| {
        let target = folder.path().join(name);
        draft.save(&target, &recorder::Cancel::new()).unwrap();
        let files = std::fs::read_dir(&target).unwrap().flatten();
        let read = files.map(|file| std::fs::read(file.path()).unwrap());
        read.map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
            .collect::<String>()
    };
    let mut draft = black_box.witness().prepare_report(incident).unwrap();
    let by_itself = saved(&draft, "plain");
    assert!(!by_itself.contains("zebra"), "{by_itself}");
    // Отмеченное содержимое уезжает: значит, проверка выше смотрела туда, где текст мог оказаться.
    let ids: Vec<_> = draft.items().map(|item| item.id).collect();
    for id in ids {
        assert!(draft.choose(id, recorder::Choice::Include));
    }
    assert!(saved(&draft, "all").contains(SECRET));
}
