//! Личные полки живого окна и чужая программа: через настоящий сокет, со своими правами и той же дорогой, что у человека.
use super::*;
use crate::{
    curve_shelf::{CurveRequest, SavedCurve},
    model::{ids::ClipId, keyframe::Easing, project::TrackKind},
    shelves::ShelvesHome,
    state::effect_note::EffectSubject,
    test_support::{sample_files, write_effect},
    ui::inspector::PresetRequest,
};
use egui_kittest::kittest::NodeT as _;
use protocol::{Refusal, ShelfItem};

const SHELVES: [Right; 1] = [Right::ChangeShelves];
const CUBE: &str = "LUT_3D_SIZE 2\n0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1\n";

impl Bench {
    /// Окно, чьи полки лежат на диске и живут без его кадров, как в настоящей программе.
    fn keeping_shelves() -> Self {
        let mut bench = Self::with_unwatched_shelves();
        bench.window.app().keep_shelves().unwrap();
        bench.window.settle();
        bench
    }

    /// То же без сторожа: на полки смотрят только просьбы.
    fn with_unwatched_shelves() -> Self {
        let mut bench = Self::new();
        let settings = bench.window.app().workspace.settings().clone();
        let shelves = ShelvesHome::in_folder(bench.folder.path());
        bench.window = Window::with_shelves(shelves);
        let app = bench.window.app();
        app.change_settings(|own| {
            own.door = settings.door.clone();
            own.autosave = false;
        });
        bench
            .window
            .harness
            .set_size(egui::Vec2::new(1360.0, 1500.0));
        bench.window.settle();
        bench
    }

    /// Ставит шаблон в проект от имени человека. Программе это пока закрыто: в шаблоне может лежать файл, а права на файлы
    /// без папки не бывает (`docs/backlog.md`).
    fn owner_places(&mut self, input: Value) {
        let session = self.window.app().controller.host().session();
        let link = crate::session::connect_window(&session).unwrap().link;
        let ask = |number, request| session.handle(link, protocol::RequestId(number), request);
        let situation = ask(1, protocol::Request::Situation);
        let protocol::ServerMessage::Situation { situation, .. } = situation else {
            panic!("положение дел не прочитать: {situation:?}");
        };
        let edit = json!({
            "operation": format!("owner-places-{}", situation.event.0),
            "place": { "variant": 1 },
            "expected": situation.revision,
            "commands": [{ "op": "template.accept", "input": input }],
        });
        let edit = protocol::Request::Edit(serde_json::from_value(edit).unwrap());
        let answer = ask(2, edit);
        let is_done = matches!(answer, protocol::ServerMessage::Receipt { .. });
        assert!(is_done, "{answer:?}");
        self.window.settle();
    }

    fn wait(&mut self, what: &str, is_done: impl Fn(&EditorApp) -> bool) {
        let until = Instant::now() + PATIENCE;
        while !is_done(self.window.harness.state()) {
            assert!(Instant::now() < until, "не дождались: {what}");
            std::thread::sleep(Duration::from_millis(2));
            self.window.settle();
        }
    }

    /// Радиусы размытия клипа, какими их рисует движок.
    fn drawn(&mut self, clip: ClipId) -> String {
        let playback = self.window.harness.state().fake_playback();
        let timeline = playback.state().timeline.clone();
        let shown = timeline.visual_clip(clip.value()).unwrap();
        format!("{:?}", shown.effects.at(shown.range.start))
    }
}

fn read(client: &Client, query: &str, input: Value) -> Result<Value, Error> {
    let main = Place::root(VariantId(1));
    let page = client.pages(query, input, main).next();
    page.expect("ответ есть всегда").map(|page| page.items)
}

fn get(client: &Client, shelf: &str, name: &str) -> Result<Value, Error> {
    read(client, "shelf.get", json!({ "shelf": shelf, "name": name }))
}

fn names(client: &Client, shelf: &str) -> Vec<String> {
    let listed = read(client, "shelf.list", json!({ "shelf": shelf })).unwrap();
    let items = listed["items"].as_array().unwrap().iter();
    let name = |item: &Value| item["name"].as_str().unwrap().to_owned();
    items.map(name).collect()
}

fn put_curve(client: &Client, name: &str, bounce: f64) -> Result<Value, Error> {
    let content = json!({ "spring": { "bounce": bounce } });
    let input = json!({ "shelf": "curves", "name": name, "content": content });
    client.act("shelf.put", input)
}

fn refusal(refused: Result<Value, Error>) -> Refusal {
    let error = refused.unwrap_err();
    error.refusal().expect("отказало ядро").clone()
}

#[track_caller]
fn assert_refused(refused: Result<Value, Error>, reason: &str) -> Refusal {
    let refused = refusal(refused);
    assert_eq!(refused.reason.as_deref(), Some(reason), "{refused:?}");
    refused
}

fn next_change(client: &Client) -> (ShelfName, Vec<ShelfItem>) {
    match client.next_news(PATIENCE).unwrap() {
        Some(News::Event(event)) => match event.body {
            EventBody::ShelfChanged { shelf, items, .. } => (shelf, items.unwrap()),
            other => panic!("ждали новости о полке: {other:?}"),
        },
        other => panic!("ждали события: {other:?}"),
    }
}

/// Кладёт на клип размытие и отдаёт номер эффекта.
fn blur(client: &Client, clip: ClipId, radius: f64) -> String {
    let revision = client.situation().unwrap().revision;
    let kind = json!({ "named": { "name": "gaussian_blur", "values": { "radius": radius } } });
    let clip = format!("clip:{}", clip.value());
    let edit = client.edit(Place::root(VariantId(1)), revision);
    let edit = edit.command("effect.add", json!({ "clip": clip, "kind": kind }));
    let created = serde_json::to_value(edit.send().unwrap().created).unwrap();
    let created = created.as_array().unwrap().iter();
    let mut ids = created.filter_map(|one| one["object"].as_str());
    let id = ids.find(|id| id.starts_with("effect:"));
    id.unwrap_or_else(|| panic!("эффекта нет среди созданного"))
        .to_owned()
}

/// Набор, который положила программа, человек видит в меню эффекта, надевает щелчком, и движок рисует уже с ним.
#[test]
fn a_preset_put_by_a_program_is_worn_by_the_person() {
    let mut bench = Bench::keeping_shelves();
    let (helper, _) = bench.helper_with(SHELVES);
    let clip = bench.window.video(0);
    blur(&helper, clip, 10.0);
    bench.window.settle();
    let app = bench.window.app();
    let placed = app.document().clip(clip).unwrap().effects().instances()[0].id();
    app.state.select_clip(clip);
    app.state.reveal_effect(clip, placed);
    bench.window.settle();
    let before = bench.drawn(clip);
    let preset = json!({
        "shelf": "effect_presets", "effect": "gaussian_blur", "name": "Dream", "content": { "radius": 37.5 },
    });
    let told = helper.act("shelf.put", preset.clone()).unwrap();
    assert_eq!(told["changed"], true);
    let file = bench.folder.file("config").join("effect-presets.json");
    let written = std::fs::read_to_string(&file).unwrap();
    assert!(written.contains("Dream"), "ответили раньше, чем записали");

    bench.window.settle();
    bench.window.click("More effect actions");
    bench.window.settle();
    bench.window.click("Dream");
    bench.window.settle();
    let after = bench.drawn(clip);
    assert_ne!(before, after);
    assert!(after.contains("37.5"), "{after}");

    // Та же просьба ещё раз ничего не меняет, а опечатка в ручке на полку не ложится.
    let again = helper.act("shelf.put", preset).unwrap();
    assert_eq!(
        (&again["changed"], &again["version"]),
        (&json!(false), &told["version"])
    );
    let wrong = |content| json!({ "shelf": "effect_presets", "effect": "gaussian_blur", "name": "Bad", "content": content });
    for (content, reason) in [
        (json!({ "radios": 3.0 }), operations::reasons::KNOB_UNKNOWN),
        (
            json!({ "radius": true }),
            operations::reasons::KNOB_VALUE_WRONG,
        ),
    ] {
        assert_refused(helper.act("shelf.put", wrong(content)), reason);
    }
    assert_eq!(names(&helper, "effect_presets"), ["Dream"]);
}

/// И обратно: сохранил и убрал человек — программа слышит, что именно, и читает то же самое.
#[test]
fn what_the_person_saves_and_deletes_a_program_hears_and_reads() {
    let mut bench = Bench::keeping_shelves();
    // Менять полки ей нельзя, а видеть — вместе с содержимым проекта.
    let helper = bench.helper();
    helper.subscribe(&[Topic::Shelves]).unwrap();
    let clip = bench.window.video(0);
    blur(&helper, clip, 12.5);
    bench.window.settle();
    let app = bench.window.app();
    let placed = app.document().clip(clip).unwrap().effects().instances()[0].id();
    app.follow_preset_request(PresetRequest::Save {
        subject: EffectSubject::Placed(placed),
        name: " Soft ".to_owned(),
        at: None,
    });
    let item = ShelfItem {
        effect: Some("gaussian_blur".to_owned()),
        name: "Soft".to_owned(),
    };
    let changed = (ShelfName::EffectPresets, vec![item]);
    assert_eq!(next_change(&helper), changed);
    let input = json!({ "shelf": "effect_presets", "effect": "gaussian_blur", "name": "Soft" });
    let soft = read(&helper, "shelf.get", input.clone()).unwrap();
    assert_eq!(soft["content"]["radius"], 12.5);

    let curve = SavedCurve {
        name: "Snappy".to_owned(),
        easing: Easing::Hold,
    };
    let app = bench.window.app();
    app.state.curves.ask(CurveRequest::Save(curve));
    app.follow_curve_requests();
    assert_eq!(next_change(&helper).0, ShelfName::Curves);
    let content = &get(&helper, "curves", "Snappy").unwrap()["content"];
    assert_eq!(*content, "hold");
    bench.wait("плавность в меню", |app| {
        app.state.curves.saved().len() == 1
    });

    let effect = property::Id::new("gaussian_blur").unwrap();
    bench.wait("набор в меню", |app| {
        app.state.effect_presets.of(effect).len() == 1
    });
    let name = "Soft".to_owned();
    let app = bench.window.app();
    app.follow_preset_request(PresetRequest::Forget { effect, name });
    assert_eq!(next_change(&helper), changed);
    assert_refused(
        read(&helper, "shelf.get", input),
        reasons::SHELF_ITEM_UNKNOWN,
    );
}

/// Каждое право проверяет ядро. Без него ни полка, ни диск не меняются, а о содержимом не сказано ни слова.
#[test]
fn without_the_right_nothing_is_told_and_nothing_changes() {
    let mut bench = Bench::keeping_shelves();
    let helper = bench.helper();
    let (keeper, connector) = bench.helper_with(SHELVES);
    put_curve(&keeper, "Secret curve", 0.3).unwrap();
    // Читать — можно, а менять — отдельное право: человек не вернёт убранного.
    assert_eq!(names(&helper, "curves"), ["Secret curve"]);
    let own = json!({ "shelf": "curves", "name": "Secret curve" });
    let renamed = json!({ "shelf": "curves", "name": "Secret curve", "to": "Other" });
    for refused in [
        put_curve(&helper, "Mine", 0.3),
        helper.act("shelf.remove", own.clone()),
        helper.act("shelf.rename", renamed),
    ] {
        assert_eq!(refusal(refused).missing_right, Some(Right::ChangeShelves));
    }
    assert_eq!(names(&helper, "curves"), ["Secret curve"]);

    // Код эффекта соберёт видеокарта: на это нужно ещё одно право.
    let files = bench.folder.file("flare");
    write_effect(&files, &sample_files());
    for shelf in ["effects", "templates"] {
        let import = json!({ "shelf": shelf, "path": files });
        let refused = refusal(keeper.act("shelf.import", import));
        assert_eq!(refused.missing_right, Some(Right::CompileShaders));
    }
    // Файл снаружи — только из разрешённых папок, и туда же — копия.
    let outside = TempDir::new("shelves-outside");
    std::fs::write(outside.file("Warm.cube"), CUBE).unwrap();
    let import = |path: PathBuf| json!({ "shelf": "luts", "path": path });
    let refused = refusal(keeper.act("shelf.import", import(outside.file("Warm.cube"))));
    assert_eq!(refused.code, RefusalCode::Forbidden, "{refused:?}");
    std::fs::write(bench.folder.file("Warm.cube"), CUBE).unwrap();
    keeper
        .act("shelf.import", import(bench.folder.file("Warm.cube")))
        .unwrap();
    let export = json!({ "shelf": "luts", "name": "Warm.cube", "path": outside.path() });
    let refused = refusal(keeper.act("shelf.export", export));
    assert_eq!(refused.code, RefusalCode::Forbidden, "{refused:?}");
    assert!(!outside.file("Warm 2.cube").exists());

    // Содержимого проекта видеть нельзя — нельзя и полок: ни ответа, ни события.
    let access = Access::usual(Level::Edit).grants_with(SHELVES).into_iter();
    let grants = access.filter(|grant| grant.right != Right::ReadContent);
    let grants = grants.collect();
    let taken = DoorAction::SetGrants { connector, grants };
    bench.window.app().door.carry_out(taken).unwrap();
    let subscribed = keeper.subscribe(&[Topic::Shelves]).unwrap();
    assert_eq!(subscribed.closed, [Topic::Shelves]);
    for (query, input) in [("shelf.list", json!({})), ("shelf.get", own)] {
        let refused = refusal(read(&keeper, query, input));
        assert_eq!(refused.missing_right, Some(Right::ReadContent), "{query}");
        assert!(!format!("{refused:?}").contains("Secret"));
    }
}

/// Имя занято, версия устарела, просьба неясна: отказ с названной причиной, а лежащее цело.
#[test]
fn a_name_is_never_taken_away_silently() {
    let mut bench = Bench::keeping_shelves();
    let (helper, _) = bench.helper_with(SHELVES);
    let first = put_curve(&helper, "Snappy", 0.2).unwrap();
    let refused = assert_refused(put_curve(&helper, "Snappy", 0.4), reasons::SHELF_NAME_TAKEN);
    assert_eq!(refused.code, RefusalCode::Conflict);
    assert_eq!(refused.details["replaces"], true);
    let bounce = |client: &Client| {
        let content = get(client, "curves", "Snappy").unwrap()["content"].clone();
        content["spring"]["bounce"].as_f64().unwrap()
    };
    assert_eq!(bounce(&helper), 0.2);
    // Человек успел заменить плавность: программа о том не знала и его работы не затрёт.
    let curve = SavedCurve {
        name: "Snappy".to_owned(),
        easing: Easing::Spring(crate::model::keyframe::Spring::new(0.6).unwrap()),
    };
    bench.wait("плавность в меню", |app| {
        app.state.curves.saved().len() == 1
    });
    let app = bench.window.app();
    app.state.curves.ask(CurveRequest::Save(curve));
    app.follow_curve_requests();
    bench.wait("замена", |app| {
        app.state.curves.saved()[0].easing
            != Easing::Spring(crate::model::keyframe::Spring::new(0.2).unwrap())
    });
    let replace = |expected: &Value| {
        json!({
            "shelf": "curves", "name": "Snappy", "content": { "spring": { "bounce": 0.4 } },
            "if_exists": "replace", "expected": expected,
        })
    };
    let refused = assert_refused(
        helper.act("shelf.put", replace(&first["version"])),
        reasons::SHELF_MOVED_ON,
    );
    assert_eq!(bounce(&helper), 0.6);
    let version = refused.details["version"].clone();
    helper.act("shelf.put", replace(&version)).unwrap();
    assert_eq!(bounce(&helper), 0.4);
    let beside = json!({
        "shelf": "curves", "name": "Snappy", "content": "hold", "if_exists": "add_number",
    });
    assert_eq!(helper.act("shelf.put", beside).unwrap()["name"], "Snappy 2");
    let rename = json!({ "shelf": "curves", "name": "Snappy 2", "to": "Snappy" });
    assert_refused(
        helper.act("shelf.rename", rename),
        reasons::SHELF_NAME_TAKEN,
    );
    let both = json!({ "shelf": "title_styles", "name": "X", "from": "clip:1", "content": {} });
    assert_refused(helper.act("shelf.put", both), reasons::MESSAGE_MALFORMED);
    assert_eq!(names(&helper, "curves"), ["Snappy", "Snappy 2"]);
}

/// Обещанное в `can` полка делает, а не названного там не делает никогда.
#[test]
fn a_shelf_does_exactly_what_it_says_it_can() {
    let mut bench = Bench::keeping_shelves();
    let (helper, _) = bench.helper_with([Right::ChangeShelves, Right::CompileShaders]);
    let listed = read(&helper, "shelf.list", json!({})).unwrap();
    let shelves = listed["shelves"].as_array().unwrap();
    assert_eq!(shelves.len(), ShelfName::ALL.len());
    let nowhere = bench.folder.file("nothing");
    for told in shelves {
        let shelf = &told["shelf"];
        let effect = (shelf == "effect_presets").then_some("gaussian_blur");
        let deeds = [
            ("put", json!({ "name": "x", "from": "clip:999" })),
            (
                "rename",
                json!({ "name": "x", "effect": effect, "to": "y" }),
            ),
            ("remove", json!({ "name": "x", "effect": effect })),
            ("import", json!({ "path": nowhere })),
            (
                "export",
                json!({ "name": "x", "path": bench.folder.path() }),
            ),
        ];
        for (deed, mut input) in deeds {
            input["shelf"] = shelf.clone();
            let refused = refusal(helper.act(&format!("shelf.{deed}"), input));
            let is_promised = told["can"].as_array().unwrap().contains(&json!(deed));
            let is_done = refused.reason.as_deref() != Some(reasons::SHELF_CANNOT);
            assert_eq!(is_promised, is_done, "{shelf} {deed}: {refused:?}");
        }
    }
}

/// Стиль и шаблон берутся из подтверждённого монтажа, ложатся на полку плиткой, и по прочитанному программа делает такие же.
#[test]
fn a_program_saves_what_stands_in_the_montage() {
    let mut bench = Bench::keeping_shelves();
    // Два последних нужны не полке, а правке, которая ставит шаблон в проект: в нём бывают код и чужие файлы.
    let rights = [
        Right::ChangeShelves,
        Right::CompileShaders,
        Right::ReadFiles,
    ];
    let (helper, _) = bench.helper_with(rights);
    let main = Place::root(VariantId(1));
    let send = |op: &str, input: Value| {
        let revision = helper.situation().unwrap().revision;
        helper
            .edit(main.clone(), revision)
            .command(op, input)
            .send()
    };
    let title = |start: &str, end: &str| {
        json!({ "new": {
            "content": { "text": { "text": "Anna" } }, "timeline": { "start": start, "end": end },
        } })
    };
    for (start, end) in [("1s", "3s"), ("4s", "6s")] {
        send("clip.connect", title(start, end)).unwrap();
    }
    bench.window.settle();
    let titles = |bench: &Bench| -> Vec<ClipId> {
        let clips = bench.window.clips(TrackKind::Text);
        clips.iter().map(|clip| clip.id()).collect()
    };
    let [first, second] = titles(&bench)[..] else {
        panic!("титров два")
    };
    let id = |clip: ClipId| format!("clip:{}", clip.value());
    let yellow = json!({ "clip": id(first), "ink": "fill", "color": "#ffcc00" });
    send("title.set_color", yellow).unwrap();
    let from = json!({ "shelf": "title_styles", "name": "Big", "from": id(first) });
    helper.act("shelf.put", from).unwrap();
    let style = get(&helper, "title_styles", "Big").unwrap();
    let mut template = style["content"].clone();
    template["name"] = "Big".into();
    send(
        "title.dress",
        json!({ "clip": id(second), "template": template }),
    )
    .unwrap();
    bench.wait("стиль на полке", |app| {
        app.state.title_styles.saved().len() == 1
    });
    let fill = |clip| {
        let clip = bench.window.harness.state().document().clip(clip).unwrap();
        clip.text_presentation().unwrap().style().look
    };
    assert_eq!(fill(first), fill(second));

    let folded = send("graphic.fold", json!({ "clips": [id(first)] })).unwrap();
    let created = serde_json::to_value(folded.created).unwrap();
    let mut created = created.as_array().unwrap().iter();
    let clip = created.find(|one| one["object"].as_str().unwrap().starts_with("clip:"));
    let graphic = &clip.unwrap()["object"];
    let from = json!({ "shelf": "templates", "name": "Plate", "from": graphic });
    let told = helper.act("shelf.put", from).unwrap();
    assert_eq!(told["name"], "Plate");
    bench.wait("плитка шаблона", |app| {
        app.state.library.templates.all.len() == 1
    });
    let read = get(&helper, "templates", "Plate").unwrap();
    assert_eq!(read["content"]["mark"], told["mark"]);
    let place = json!({ "template": read["content"], "delivery": { "place": { "at": "7s" } } });
    let before = bench.window.app().document().compounds().len();
    let refused = send("template.accept", place.clone()).unwrap_err();
    let missing = refused.refusal().and_then(|refusal| refusal.missing_right);
    assert_eq!(missing, Some(Right::ReadFiles));
    bench.owner_places(place);
    assert_eq!(bench.window.app().document().compounds().len(), before + 1);
    // Убранный шаблон не стёрт: он лежит рядом, в папке убранного.
    let own = json!({ "shelf": "templates", "name": "Plate" });
    helper.act("shelf.remove", own).unwrap();
    let removed = bench.folder.file("data").join("templates/Removed");
    assert_eq!(std::fs::read_dir(removed).unwrap().count(), 1);
    bench.wait("плитки нет", |app| {
        app.state.library.templates.all.is_empty()
    });
}

/// Графика помнит издание шаблона, из которого пришла, а полка называет то, что лежит на ней сейчас. Шаблон сохранили заново — издания
/// разошлись, и программа видит это двумя чтениями.
#[test]
fn a_program_sees_that_a_template_has_a_new_edition() {
    let mut bench = Bench::keeping_shelves();
    let rights = [
        Right::ChangeShelves,
        Right::CompileShaders,
        Right::ReadFiles,
    ];
    let (helper, _) = bench.helper_with(rights);
    let main = Place::root(VariantId(1));
    let send = |op: &str, input: Value| {
        let revision = helper.situation().unwrap().revision;
        let edit = helper.edit(main.clone(), revision).command(op, input);
        serde_json::to_value(edit.send().unwrap().created).unwrap()
    };
    let clip_in = |created: Value| {
        let mut objects = created.as_array().unwrap().iter().map(|one| &one["object"]);
        let clip = objects.find(|one| one.as_str().unwrap().starts_with("clip:"));
        clip.unwrap().clone()
    };
    let graphic = |words: &str, start: &str, end: &str| {
        let title = json!({ "new": {
            "content": { "text": { "text": words } }, "timeline": { "start": start, "end": end },
        } });
        let title = clip_in(send("clip.connect", title));
        clip_in(send("graphic.fold", json!({ "clips": [title] })))
    };
    let save = |from: Value| {
        let item = json!({
            "shelf": "templates", "name": "Plate", "from": from, "if_exists": "replace",
        });
        helper.act("shelf.put", item).unwrap();
    };
    save(graphic("Anna", "1s", "3s"));
    let template = get(&helper, "templates", "Plate").unwrap()["content"].clone();
    let place = json!({ "template": template, "delivery": { "place": { "at": "7s" } } });
    bench.owner_places(place);
    let marks = || {
        let read = |query: &str, input: Value| {
            let page = helper.pages(query, input, main.clone()).next();
            page.unwrap().unwrap().items
        };
        let graphics = read("graphic.list", json!({}));
        let mut graphics = graphics.as_array().unwrap().iter();
        let own = graphics.find_map(|one| one["template"].is_object().then(|| &one["template"]));
        let shelved = read("shelf.list", json!({ "shelf": "templates" }));
        (own.unwrap().clone(), shelved["items"][0]["mark"].clone())
    };
    let (own, shelved) = marks();
    assert_eq!(own, shelved, "графика нового издания и есть");
    save(graphic("Boris", "4s", "6s"));
    let (own, shelved) = marks();
    assert_eq!(own["key"], shelved["key"], "шаблон тот же");
    assert_ne!(own["edition"], shelved["edition"], "а издание новее");
}

/// Человек скопировал файл шаблона, и тут же программа сохраняет свой: чужую копию замечают попутно, но её подписывает ядро, а
/// не просьба.
#[test]
fn a_file_noticed_along_the_way_is_not_signed_by_the_request() {
    // Сторожа у полок нет: замечает только сама просьба, и порядок взглядов всегда один.
    let mut bench = Bench::with_unwatched_shelves();
    let (helper, _) = bench.helper_with(SHELVES);
    let main = Place::root(VariantId(1));
    let send = |op: &str, input: Value| {
        let revision = helper.situation().unwrap().revision;
        helper
            .edit(main.clone(), revision)
            .command(op, input)
            .send()
    };
    let title = json!({ "new": {
        "content": { "text": { "text": "Anna" } }, "timeline": { "start": "1s", "end": "3s" },
    } });
    send("clip.connect", title).unwrap();
    bench.window.settle();
    let clip = bench.window.clips(TrackKind::Text)[0].id();
    let clips = json!({ "clips": [format!("clip:{}", clip.value())] });
    let folded = send("graphic.fold", clips).unwrap();
    let created = serde_json::to_value(folded.created).unwrap();
    let mut created = created.as_array().unwrap().iter();
    let graphic = created.find(|one| one["object"].as_str().unwrap().starts_with("clip:"));
    let graphic = graphic.unwrap()["object"].clone();
    let put = |name: &str| {
        let from = json!({ "shelf": "templates", "name": name, "from": graphic });
        helper.act("shelf.put", from).unwrap()
    };
    put("Plate");
    helper.subscribe(&[Topic::Shelves]).unwrap();
    let home = bench.folder.file("data").join("templates");
    let own = std::fs::read_dir(&home).unwrap().flatten();
    let plate = own.map(|entry| entry.path()).find(|path| path.is_file());
    let plate = plate.unwrap();
    let copy = plate
        .with_file_name("Copy")
        .with_extension(plate.extension().unwrap());
    std::fs::copy(plate, copy).unwrap();
    put("Second");
    let next = || match helper.next_news(PATIENCE).unwrap() {
        Some(News::Event(event)) => {
            let EventBody::ShelfChanged { items, .. } = event.body else {
                panic!("ждали новости о полке: {:?}", event.body)
            };
            let names = items.unwrap().into_iter().map(|item| item.name);
            (
                names.collect::<Vec<_>>(),
                event.client.is_some(),
                event.operation.is_some(),
            )
        }
        other => panic!("ждали события: {other:?}"),
    };
    assert_eq!(next(), (vec!["Copy".to_owned()], false, false));
    assert_eq!(next(), (vec!["Second".to_owned()], true, true));
}

/// Человек тянет ручку, а программа сохраняет набор: на полку ложится подтверждённое, а не то, что под рукой.
#[test]
fn an_unfinished_gesture_never_reaches_a_shelf() {
    let mut bench = Bench::keeping_shelves();
    let (helper, _) = bench.helper_with(SHELVES);
    let clip = bench.window.video(0);
    let effect = blur(&helper, clip, 10.0);
    bench.window.settle();
    let app = bench.window.app();
    let placed = app.document().clip(clip).unwrap().effects().instances()[0].clone();
    let radius = property::Id::new("radius").unwrap();
    let kind = placed.kind().with_value(radius, &90.0_f32.into()).unwrap();
    let pulled = EditorCommand::SetClipEffectKind {
        clip,
        effect: placed.id(),
        kind,
    };
    app.apply_actions(vec![
        EditorAction::BeginGesture,
        EditorAction::Preview(pulled),
    ]);
    assert!(app.controller.gesture_active());
    let from = json!({ "shelf": "effect_presets", "name": "Mine", "from": effect });
    helper.act("shelf.put", from).unwrap();
    app.follow_preset_request(PresetRequest::Save {
        subject: EffectSubject::Placed(placed.id()),
        name: "Theirs".to_owned(),
        at: None,
    });
    let own = |name| json!({ "shelf": "effect_presets", "effect": "gaussian_blur", "name": name });
    for name in ["Mine", "Theirs"] {
        let until = Instant::now() + PATIENCE;
        let content = loop {
            match read(&helper, "shelf.get", own(name)) {
                Ok(told) => break told["content"].clone(),
                Err(error) => assert!(Instant::now() < until, "{name}: {error:?}"),
            }
        };
        assert_eq!(content["radius"], 10.0, "{name}");
    }
}

/// Человек заменяет и убирает то, что видит. Программа сменила вещь, пока окно не рисовало, — остаётся её, а человеку сказано почему.
#[test]
fn a_person_does_not_lose_what_they_have_not_seen() {
    let mut bench = Bench::keeping_shelves();
    let (helper, _) = bench.helper_with(SHELVES);
    put_curve(&helper, "Snappy", 0.2).unwrap();
    bench.wait("плавность в меню", |app| {
        app.state.curves.saved().len() == 1
    });
    let replace = json!({
        "shelf": "curves", "name": "Snappy", "content": { "spring": { "bounce": 0.4 } }, "if_exists": "replace",
    });
    let save = |name: &str| {
        CurveRequest::Save(SavedCurve {
            name: name.to_owned(),
            easing: Easing::Hold,
        })
    };
    let forget = CurveRequest::Forget {
        name: "Snappy".to_owned(),
    };
    for (bounce, request, told) in [
        (0.3, save("Snappy"), "just changed by another program"),
        (0.4, forget, "just changed by another program"),
        (0.5, save("New"), "is taken"),
    ] {
        // Кадра между просьбой программы и рукой человека нет: окно показывает прежнее.
        let mut replace = replace.clone();
        replace["content"]["spring"]["bounce"] = json!(bounce);
        helper.act("shelf.put", replace).unwrap();
        if told == "is taken" {
            put_curve(&helper, "New", 0.5).unwrap();
        }
        let app = bench.window.app();
        app.state.last_notice = None;
        app.state.curves.ask(request);
        app.follow_curve_requests();
        bench.wait("ответ человеку", |app| {
            app.state.last_notice.is_some()
        });
        let notice = bench.window.app().state.last_notice.clone().unwrap();
        assert!(notice.contains(told), "{notice}");
        let content = get(&helper, "curves", "Snappy").unwrap()["content"].clone();
        assert!(
            content["spring"].is_object(),
            "работа программы цела: {content}"
        );
    }
    let content = get(&helper, "curves", "New").unwrap()["content"].clone();
    assert!(content["spring"].is_object(), "{content}");
}

/// Место переключателя с этой подписью.
fn switch_at(bench: &mut Bench, label: &str) -> egui::Rect {
    let is_words = egui::accesskit::Role::Label;
    let mut nodes = bench.window.harness.get_all_by_label(label);
    let switch = nodes.find(|node| node.accesskit_node().role() != is_words);
    switch.unwrap().rect()
}

/// Подписи не шире своей колонки: переключатели стоят один под другим, как ни назови право.
#[test]
fn the_switches_of_a_program_stand_in_one_column() {
    let mut bench = Bench::keeping_shelves();
    let _helper = bench.helper_with([]);
    let app = bench.window.app();
    app.open_settings();
    app.state.settings.page = SettingsPage::Connections;
    bench.window.settle();
    bench.window.click("Change…");
    let left = switch_at(&mut bench, "Change the editor settings").left();
    for label in [
        "See the editor settings",
        "Change your presets",
        "Bring its own effects",
        "Download models",
    ] {
        assert_eq!(switch_at(&mut bench, label).left(), left, "{label}");
    }
}

/// Человек читает, что именно сделала программа: сохранила набор, убрала плавность, добавила шрифт.
#[test]
fn the_page_names_what_a_program_put_on_a_shelf() {
    let mut bench = Bench::keeping_shelves();
    let (helper, _) = bench.helper_with([Right::ChangeShelves, Right::ReadFiles]);
    let app = bench.window.app();
    app.open_settings();
    app.state.settings.page = SettingsPage::Connections;
    let font = bench.folder.file("mono.ttf");
    std::fs::write(&font, lettering::DEFAULT_FONT).unwrap();
    let mine = json!({ "shelf": "curves", "name": "Mine", "content": "hold" });
    let renamed = json!({ "shelf": "curves", "name": "Mine", "to": "Other" });
    let other = json!({ "shelf": "curves", "name": "Other" });
    for (action, input, told) in [
        ("shelf.put", mine, "Saved a curve"),
        ("shelf.rename", renamed, "Renamed a curve"),
        ("shelf.remove", other, "Removed a curve"),
        (
            "shelf.import",
            json!({ "shelf": "fonts", "path": font }),
            "Added a font",
        ),
    ] {
        helper.act(action, input).unwrap();
        bench.wait(told, |app| {
            let deed = app.door_view().connectors[0].last_deed.clone();
            deed.is_some_and(
                |deed| matches!(deed.what, What::Acted { action: own, .. } if own == action),
            )
        });
        bench.window.settle();
        let line = format!("Last: {told} · just now");
        let shown = bench.window.harness.query_by_label_contains(&line);
        assert!(shown.is_some(), "{line}");
    }
}

/// Право на полки и на свой код человек даёт и забирает в окне, каждое само по себе. Ступень от этого «своей» не становится.
#[test]
fn the_person_opens_the_shelves_to_a_program_on_the_page() {
    const SHELVES: &str = "Change your presets";
    const EFFECTS: &str = "Bring its own effects";
    let mut bench = Bench::keeping_shelves();
    let (helper, _) = bench.helper_with([]);
    let app = bench.window.app();
    app.open_settings();
    app.state.settings.page = SettingsPage::Connections;
    bench.window.settle();
    bench.window.click("Change…");
    let files = bench.folder.file("flare");
    write_effect(&files, &sample_files());
    let lets = |client: &Client| {
        let effect = json!({ "shelf": "effects", "path": files });
        let effect = client.act("shelf.import", effect).is_ok();
        (put_curve(client, "Mine", 0.3).is_ok(), effect)
    };
    assert_eq!(lets(&helper), (false, false), "сперва закрыто");
    let steps = [
        (EFFECTS, (false, false)),
        (SHELVES, (true, true)),
        (EFFECTS, (true, false)),
        (SHELVES, (false, false)),
    ];
    for (label, expected) in steps {
        let words = bench.window.harness.get_all_by_label(label).next();
        words.unwrap().scroll_to_me();
        bench.window.settle();
        bench.window.click_control(label);
        bench.window.settle();
        assert_eq!(lets(&helper), expected, "{label}");
    }
    let known = &bench.window.app().door_view().connectors[0];
    assert_eq!(known.access.as_ref().unwrap().level, Level::Edit);
}
