//! Матрица «право × действие» по реестру живой программы: всё, что она объявляет, без своего права не начать. Новое действие без
//! строки здесь, право, снятое с действия, и право, названное входом без пробы, делают проверку красной. Дороги, которые
//! у всех действий общие (отзыв, подписка, аренда, начатая работа), проверяет `crates/kernel/tests/roads.rs`.
use super::*;
use crate::{black_box::BlackBox, workspace::BlackBoxSettings};
use protocol::{
    Action, Capability, EventNumber, OperationId, Read, Refusal, Request, RequestId, Revision,
    Variant, VariantId,
};
use std::collections::{BTreeMap, BTreeSet};
use trace::Recorder;

/// Права всего, что не команда и не чтение языка: у тех право одно на всех. Строку сюда вписывают вместе с новым действием и
/// решают при этом, каким правом оно закрыто.
const DECLARED: &[(&str, &[Right])] = &[
    ("variant.make", &[Right::EditOwnVariant, Right::ReadProject]),
    ("variant.rename", &[Right::EditOwnVariant]),
    ("variant.remove", &[Right::EditOwnVariant]),
    ("variant.choose", &[Right::ReadProject]),
    ("variant.accept", &[Right::Merge, Right::ReadProject]),
    ("history.revert", &[Right::EditOwnVariant]),
    ("variant.list", &[Right::ReadProject]),
    ("variant.compare", &[Right::ReadProject]),
    ("history.list", &[Right::ReadProject]),
    ("project.save", &[Right::SaveProject]),
    ("project.save_as", &[Right::SaveProject, Right::WriteFiles]),
    ("project.open", &[Right::EditDirectly, Right::ReadFiles]),
    ("project.new", &[Right::EditDirectly]),
    ("export.video", &[Right::Export, Right::WriteFiles]),
    (
        "diagnostics.capture",
        &[Right::ReadDeep, Right::Engineering],
    ),
    (
        "diagnostics.save_report",
        &[Right::ReadDeep, Right::WriteFiles],
    ),
    ("sound.balance", &[Right::EditDirectly]),
    ("models.fetch", &[Right::Network]),
    (
        "media.source.relink",
        &[Right::EditDirectly, Right::ReadFiles],
    ),
    (
        "media.source.renew",
        &[Right::EditDirectly, Right::ReadFiles],
    ),
    (
        "media.source.check",
        &[Right::EditDirectly, Right::ReadFiles],
    ),
    ("settings.set", &[Right::ChangeSettings]),
    ("settings.reset", &[Right::ChangeSettings]),
    ("shelf.put", &[Right::ChangeShelves]),
    ("shelf.rename", &[Right::ChangeShelves]),
    ("shelf.remove", &[Right::ChangeShelves]),
    ("shelf.import", &[Right::ChangeShelves]),
    ("shelf.export", &[Right::ChangeShelves]),
    ("window.point_at", &[Right::ControlPlayback]),
    ("voice.record", &[Right::Microphone, Right::EditDirectly]),
    ("voice.stop", &[]),
    ("voice.recording", &[Right::ReadProject]),
    (
        "voice.find_unfinished",
        &[Right::Microphone, Right::ReadFiles],
    ),
    ("voice.restore", &[Right::Microphone, Right::WriteFiles]),
    ("voice.discard", &[Right::Microphone, Right::WriteFiles]),
    ("voice.set_aside", &[Right::Microphone, Right::WriteFiles]),
    ("player.play", &[Right::ControlPlayback]),
    ("player.pause", &[Right::ControlPlayback]),
    ("player.seek", &[Right::ControlPlayback]),
    ("project.frame", &[Right::ReadFrames]),
    ("project.sound", &[Right::ReadSound]),
    ("diagnostics.captured_picture", &[Right::ReadFrames]),
    ("diagnostics.captured_sound", &[Right::ReadSound]),
    ("diagnostics.captured_numbers", &[Right::ReadDeep]),
    ("diagnostics.status", &[Right::ReadTelemetry]),
    ("diagnostics.incidents", &[Right::ReadTelemetry]),
    ("engine.memory", &[Right::ReadTelemetry]),
    ("engine.cache", &[Right::ReadTelemetry]),
    ("engine.physics", &[Right::ReadTelemetry]),
    ("diagnostics.report", &[Right::ReadDeep]),
    ("diagnostics.journal", &[Right::ReadDeep]),
    ("diagnostics.explain", &[Right::ReadDeep]),
    ("diagnostics.chain", &[Right::ReadDeep]),
    ("diagnostics.captures", &[Right::ReadDeep]),
    ("diagnostics.contents", &[Right::ReadDeep]),
    ("color.path", &[Right::ReadFrames]),
    ("color.scopes", &[Right::ReadFrames]),
    ("sound.measure", &[Right::ReadSound]),
    ("sound.events", &[Right::ReadSound]),
    ("sound.route", &[Right::ReadSound]),
    ("project.problems", &[Right::ReadProject]),
    ("motion.heard", &[Right::ReadProject]),
    ("graphic.rows", &[Right::ReadContent]),
    ("models.list", &[Right::ReadTelemetry]),
    ("settings.list", &[Right::ReadSettings]),
    ("settings.get", &[Right::ReadSettings]),
    ("shelf.list", &[Right::ReadContent]),
    ("shelf.get", &[Right::ReadContent]),
    ("window.state", &[Right::ReadProject]),
    ("window.controls", &[Right::ReadProject]),
    ("preview.shown", &[Right::ReadProject]),
    ("player.levels", &[Right::ReadSound]),
    ("window.notice", &[Right::ReadProject]),
    ("export.retry", &[Right::Export, Right::WriteFiles]),
    ("effect.check", &[Right::CompileShaders]),
    ("cache.measure", &[Right::Engineering]),
    ("proxy.try", &[Right::Engineering]),
    ("cache.prepare", &[Right::Engineering]),
    ("physics.keep", &[Right::SaveProject, Right::WriteFiles]),
    ("physics.forget", &[Right::SaveProject, Right::WriteFiles]),
    ("physics.move", &[Right::SaveProject, Right::WriteFiles]),
    ("physics.kept", &[Right::ReadProject]),
    ("captions.export", &[Right::ReadContent, Right::WriteFiles]),
    ("cache.clear", &[Right::Engineering]),
    ("cache.tidy", &[Right::Engineering]),
    ("cache.forget", &[]),
    ("cache.waiting", &[Right::ReadProject]),
    ("sound.hear", &[Right::ReadContent]),
    ("media.import", &[Right::EditDirectly, Right::ReadFiles]),
    ("drawing.import", &[Right::EditDirectly, Right::ReadFiles]),
    ("drawing.refresh", &[Right::EditDirectly, Right::ReadFiles]),
    ("table.import", &[Right::EditDirectly, Right::ReadFiles]),
    ("table.refresh", &[Right::EditDirectly, Right::ReadFiles]),
    ("voice.clean", &[Right::EditDirectly]),
    ("color.match", &[Right::EditDirectly, Right::ReadFrames]),
    (
        "speech.transcribe",
        &[Right::EditDirectly, Right::ReadContent],
    ),
    ("speech.stop", &[]),
    ("tracking.attach", &[Right::EditDirectly]),
    ("tracking.object.search", &[Right::EditDirectly]),
    ("tracking.object.repair", &[Right::EditDirectly]),
    ("tracking.object.track_again", &[Right::EditDirectly]),
    ("masks.cut_out", &[Right::EditDirectly]),
    ("masks.pick", &[Right::EditDirectly]),
    ("tracking.surface.cover", &[Right::EditDirectly]),
    ("stabilize.study", &[Right::EditDirectly]),
    ("export.list", &[Right::ReadProject]),
    ("effect.trials", &[Right::ReadContent]),
    ("cache.formats", &[Right::ReadTelemetry]),
    ("cache.progress", &[Right::ReadProject]),
    ("cache.clips", &[Right::ReadProject]),
    ("cache.frames", &[Right::ReadProject]),
    ("media.imports", &[Right::ReadContent]),
    ("drawing.problems", &[Right::ReadContent]),
    ("table.problems", &[Right::ReadContent]),
    ("voice.status", &[Right::ReadProject]),
    ("speech.words", &[Right::ReadContent]),
    ("speech.gaps", &[Right::ReadContent]),
    ("speech.status", &[Right::ReadProject]),
    ("tracking.path", &[Right::ReadProject]),
    ("masks.progress", &[Right::ReadProject]),
    ("tracking.surface.progress", &[Right::ReadProject]),
    ("stabilize.progress", &[Right::ReadProject]),
];

/// Права сверх объявленных, которых требует названное во входе. Команды называют их пометками своих схем, остальные — здесь.
const BY_INPUT: &[(&str, &[Right])] = &[
    ("project.open", &[Right::SaveProject]),
    ("project.new", &[Right::SaveProject]),
    ("export.retry", &[Right::ReadContent]),
    (
        "settings.set",
        &[Right::ReadFiles, Right::WriteFiles, Right::Engineering],
    ),
    (
        "settings.reset",
        &[Right::ReadFiles, Right::WriteFiles, Right::Engineering],
    ),
    (
        "shelf.put",
        &[
            Right::ReadProject,
            Right::ReadContent,
            Right::CompileShaders,
        ],
    ),
    ("shelf.import", &[Right::ReadFiles, Right::CompileShaders]),
    ("shelf.export", &[Right::WriteFiles, Right::ReadContent]),
];

/// Команды, чьё содержимое может нести свой код: ему нужно `compile_shaders`. Список независим от пометок схем: снятая с одной
/// команды пометка краснит проверку, даже если та же проверка стоит у соседней.
const BRING_CODE: &[&str] = &[
    "captions.edit",
    "captions.place",
    "clip.connect",
    "clip.insert",
    "effect.add",
    "effect.add_layer",
    "effect.add_shared",
    "effect.replace",
    "effect.set_code",
    "effect.update_everywhere",
    "effect_folder.add",
    "motion.add",
    "motion.change",
    "motion.replace_all",
    "physics.set_release",
    "title.dress",
    "track.add_effect",
    "track.replace_effect",
    "transition.add",
    "transition.set_kind",
];

/// Команды, называющие файл на диске: им нужно `read_files`.
const NAME_FILES: &[&str] = &[
    "graphic.add_drawing",
    "graphic.update_drawing",
    "media.add",
    "media.relink",
    "table.add",
    "table.set_file",
    "voice.add_take",
];

/// Несут и то и другое: записанный кусок проекта или шаблон из файла.
const BRING_BOTH: &[&str] = &[
    "clip.paste",
    "clip.paste_attributes",
    "clip.paste_effects",
    "template.accept",
];

/// Свою работу отменяет тот, кто её заказал: права на это не нужно, чужую отменяет только владелец.
const WITHOUT_RIGHTS: &[&str] = &["job.cancel"];

fn declared_by_input() -> BTreeMap<String, BTreeSet<Right>> {
    let rows = BY_INPUT
        .iter()
        .map(|(id, rights)| ((*id).to_owned(), rights.iter().copied().collect()));
    let marked = [
        (BRING_CODE, &[Right::CompileShaders][..]),
        (NAME_FILES, &[Right::ReadFiles]),
        (BRING_BOTH, &[Right::ReadFiles, Right::CompileShaders]),
    ];
    let marked = marked.into_iter().flat_map(|(commands, rights)| {
        let rights: BTreeSet<Right> = rights.iter().copied().collect();
        let of_command = move |id: &&str| ((*id).to_owned(), rights.clone());
        commands.iter().map(of_command)
    });
    // Группа несёт чужие команды, поэтому ей может понадобиться всё, что нужно любой из них.
    let of_group = BTreeSet::from([Right::ReadFiles, Right::CompileShaders]);
    let group = [("edit.group".to_owned(), of_group)];
    rows.chain(marked).chain(group).collect()
}

pub(super) fn host(bench: &mut Bench) -> Host {
    bench.window.app().controller.host().clone()
}

fn declared() -> BTreeMap<String, Vec<Right>> {
    let rows = DECLARED
        .iter()
        .map(|(id, rights)| ((*id).to_owned(), rights.to_vec()));
    let language = operations::capabilities().into_iter().map(|own| {
        let rights = match own.kind {
            CapabilityKind::Command => vec![Right::EditOwnVariant],
            _ => vec![Right::ReadProject],
        };
        (own.id, rights)
    });
    rows.chain(language).collect()
}

#[test]
fn every_action_of_the_program_names_its_rights() {
    let mut bench = Bench::new();
    let host = host(&mut bench);
    let session = host.session();
    let (all, _) = session.capabilities();
    let known = declared();
    let by_input = declared_by_input();
    let mut wrong = Vec::new();
    for capability in all {
        let named: BTreeSet<Right> = capability.rights_by_input.iter().copied().collect();
        if by_input.get(&capability.id).cloned().unwrap_or_default() != named {
            wrong.push(format!("{} по входу: {named:?}", capability.id));
        }
        let id = capability.id.as_str();
        let is_open = WITHOUT_RIGHTS.contains(&id) && capability.rights.is_empty();
        let as_declared = known.get(id) == Some(&capability.rights);
        if !is_open && !as_declared {
            wrong.push(format!("(\"{id}\", &{:?}),", capability.rights));
        }
    }
    assert!(
        wrong.is_empty(),
        "не так, как объявлено:\n{}",
        wrong.join("\n")
    );
}

/// Всё, кроме названного: файлы — в одной папке.
fn everything_but(host: &Host, folder: &str, missing: &[Right]) -> Rights {
    let grants = Right::ALL.iter().filter(|right| !missing.contains(right));
    let grants = grants.map(|right| Grant {
        right: *right,
        decision: Decision::Allow,
        scope: Scope {
            folders: matches!(right, Right::ReadFiles | Right::WriteFiles)
                .then(|| folder.to_owned())
                .into_iter()
                .collect(),
            ..Scope::default()
        },
    });
    Rights::read(&DiskFiles, host.signed(grants.collect()))
}

/// Программа, которой сперва разрешено всё. Права ей меняют на ходу: подключений у сессии немного.
fn probe(host: &Host, folder: &str) -> (ConnectorId, Link) {
    let connector = ConnectorId::new("probe").unwrap();
    host.load_rights(&connector, everything_but(host, folder, &[]))
        .unwrap();
    let deliveries = vec![Delivery::Raw];
    let joined = host.session().connect(Arrival {
        greeting: Greeting {
            version: protocol::VERSION,
            name: ClientName::new("Probe").unwrap(),
            resume: None,
            deliveries: deliveries.clone(),
        },
        standing: Standing::Guest(connector.clone()),
        kind: ClientKind::Program,
        deliveries,
    });
    (connector, joined.unwrap().link)
}

/// Что действиям самой сессии назвать: они разбирают вход раньше прав. Всем прочим он пуст.
#[derive(Clone, Copy)]
struct Known {
    /// Событие, при котором программа знает открытый проект.
    seen: EventNumber,
    /// Ветка от главной: принять можно только работу такой.
    child: VariantId,
    revision: Revision,
}

fn input_of(id: &str, known: Known) -> Value {
    let child = known.child;
    let at = known.revision;
    match id {
        "variant.make" => json!({ "name": "Another" }),
        "variant.rename" => json!({ "variant": child, "name": "Another", "at": at }),
        "variant.remove" => json!({ "variant": child, "at": at }),
        "variant.choose" => json!({ "variant": child }),
        "variant.accept" => json!({ "from": child, "at": at }),
        "history.revert" => json!({ "edit": at }),
        _ => json!({}),
    }
}

/// Заводит ветку и запоминает всё, что дальше называют действиям.
fn known(host: &Host, link: Link) -> Known {
    let ask = |request| host.session().handle(link, RequestId(1), request);
    let ServerMessage::Situation { situation, .. } = ask(Request::Situation) else {
        panic!("положение дел не прочитать");
    };
    let make = Request::Act(Action {
        operation: OperationId::new("matrix-child").unwrap(),
        seen: Some(situation.event),
        action: "variant.make".to_owned(),
        input: json!({ "name": "Child" }),
    });
    let ServerMessage::Done { output, .. } = ask(make) else {
        panic!("ветку не завести");
    };
    let child: Variant = serde_json::from_value(output).unwrap();
    Known {
        seen: situation.event,
        child: child.id,
        revision: child.revision,
    }
}

/// Просьба о названной возможности дорогой её рода: право сверяют раньше, чем смотрят, есть ли такое и годится ли оно.
fn request(capability: &Capability, number: usize, known: Known) -> Request {
    let id = capability.id.clone();
    let main = Place::root(VariantId(1));
    let key = format!("matrix-{number}");
    match capability.kind {
        CapabilityKind::Query => Request::Read(Read {
            query: id,
            input: json!({}),
            place: main,
            state: Default::default(),
            at: None,
            page: None,
        }),
        CapabilityKind::Resource => Request::Acquire {
            resource: id,
            input: json!({}),
            place: main,
        },
        CapabilityKind::Command => {
            let edit = json!({
                "operation": key,
                "place": { "variant": 1 },
                "expected": 0,
                "commands": [{ "op": id, "input": capability.input.get("examples") }],
            });
            Request::Edit(serde_json::from_value(edit).unwrap())
        }
        _ => Request::Act(Action {
            operation: OperationId::new(key).unwrap(),
            seen: Some(known.seen),
            input: input_of(&id, known),
            action: id,
        }),
    }
}

fn refusal(host: &Host, link: Link, request: Request) -> Option<Refusal> {
    match host.session().handle(link, RequestId(1), request) {
        ServerMessage::Refused { refusal, .. } => Some(refusal),
        _ => None,
    }
}

/// Отняли одно право — всё, что его объявляет, отказывает именно из-за него.
#[test]
fn without_its_right_nothing_starts() {
    let mut bench = Bench::new();
    let host = host(&mut bench);
    let session = host.session();
    let (all, _) = session.capabilities();
    let folder = bench.folder.path().display().to_string();
    let mut wrong = Vec::new();
    let mut checked = 0;
    let (connector, link) = probe(&host, &folder);
    let known = known(&host, link);
    for right in Right::ALL {
        // Право на свой вариант заменяет право на чужой: правка ветки, которая не своя, идёт по нему.
        let missing: &[Right] = match right {
            Right::EditOwnVariant => &[Right::EditOwnVariant, Right::EditDirectly],
            right => std::slice::from_ref(right),
        };
        host.set_rights(&connector, everything_but(&host, &folder, missing));
        let holders = all.iter().filter(|own| own.rights.contains(right));
        for capability in holders {
            checked += 1;
            let asked = refusal(&host, link, request(capability, checked, known));
            let named = asked.as_ref().and_then(|refusal| refusal.missing_right);
            if !named.is_some_and(|named| missing.contains(&named)) {
                let told = asked.map(|refusal| format!("{:?} {:?}", refusal.code, refusal.reason));
                wrong.push(format!("{right:?} {}: {told:?}", capability.id));
            }
        }
    }
    assert!(wrong.is_empty(), "начато без права:\n{}", wrong.join("\n"));
    assert!(checked > all.len() / 2, "проверено всего {checked}");
}

/// Чем назвать действию то, ради чего ему нужно это право. `None` — пробы нет.
fn probe_input(id: &str, right: Right, folder: &str) -> Option<Value> {
    let file = format!("{folder}/probe.bin");
    let language: Value = serde_json::from_str(include_str!("../../../docs/core/language.json"))
        .expect("описание языка");
    let example = |command: &str| language["commands"]["operations"][command]["example"].clone();
    let shelf = |name: &str| json!({ "shelf": name, "name": "probe" });
    let added = || {
        let mut added = example("media.add");
        added["file"]["path"] = json!(file);
        added
    };
    Some(match (id, right) {
        // Сберечь работу, расставаясь с ней, — это записать её на диск.
        ("project.open", Right::SaveProject) => {
            json!({ "path": format!("{folder}/probe.fcreator"), "unsaved": "save" })
        }
        ("project.new", Right::SaveProject) => json!({ "unsaved": "save" }),
        ("settings.set", Right::Engineering) => json!({ "values": { "history.states": 50 } }),
        ("settings.set", Right::ReadFiles) => json!({ "values": { "proxies.always": [file] } }),
        ("settings.set", Right::WriteFiles) => json!({ "values": { "storage.folder": folder } }),
        ("settings.reset", Right::Engineering) => json!({ "names": ["history.states"] }),
        ("settings.reset", Right::ReadFiles) => json!({ "names": ["proxies.always"] }),
        ("settings.reset", Right::WriteFiles) => json!({ "names": ["storage.folder"] }),
        ("shelf.put", Right::CompileShaders) => shelf("effects"),
        ("shelf.put", Right::ReadProject | Right::ReadContent) => {
            json!({ "shelf": "templates", "name": "probe", "from": "clip:1" })
        }
        ("shelf.import", Right::ReadFiles) => json!({ "shelf": "curves", "path": file }),
        ("shelf.import", Right::CompileShaders) => json!({ "shelf": "effects", "path": folder }),
        ("shelf.export", _) => json!({ "shelf": "curves", "name": "probe", "path": folder }),
        ("media.add", Right::ReadFiles) => added(),
        ("effect.set_code", Right::CompileShaders) => example(id),
        // Группа несёт чужие команды, и права у неё — их.
        ("edit.group", Right::ReadFiles) => {
            json!({ "commands": [{ "op": "media.add", "input": added() }] })
        }
        _ => return None,
    })
}

/// Отняли право, которого требует только названное во входе, — отказ называет именно его. Команд много, а путь у них один:
/// им хватает пробы на каждое право, всем прочим — на каждую пару.
#[test]
fn without_a_right_named_by_the_input_nothing_starts() {
    let mut bench = Bench::new();
    let host = host(&mut bench);
    let session = host.session();
    let (all, _) = session.capabilities();
    let folder = bench.folder.path().display().to_string();
    let (connector, link) = probe(&host, &folder);
    let known = known(&host, link);
    let mut wrong = Vec::new();
    let mut of_commands = BTreeMap::new();
    // Под одним ключом действие зовут один раз, а проб у него несколько.
    let mut asked_times = 0;
    for capability in all.iter() {
        for right in capability.rights_by_input.iter().copied() {
            // Это право называет не вход, а то, чьё видео повторяют: пробу с чужим видео держит `ports::tests::orders` движка.
            if (capability.id.as_str(), right) == ("export.retry", Right::ReadContent) {
                continue;
            }
            let is_command = capability.kind == CapabilityKind::Command;
            let probed = of_commands.entry(right).or_insert(false);
            let Some(input) = probe_input(&capability.id, right, &folder) else {
                if !is_command {
                    wrong.push(format!("{} {right:?}: нет пробы", capability.id));
                }
                continue;
            };
            *probed |= is_command;
            asked_times += 1;
            host.set_rights(&connector, everything_but(&host, &folder, &[right]));
            let asked = match request(capability, asked_times, known) {
                Request::Act(action) => Request::Act(Action { input, ..action }),
                Request::Edit(mut edit) => {
                    edit.commands[0].input = input;
                    Request::Edit(edit)
                }
                other => other,
            };
            let asked = refusal(&host, link, asked);
            let named = asked.as_ref().and_then(|refusal| refusal.missing_right);
            if named != Some(right) {
                let told = asked.map(|refusal| format!("{:?} {:?}", refusal.code, refusal.reason));
                wrong.push(format!("{} {right:?}: {told:?}", capability.id));
            }
        }
    }
    let commands_without = of_commands.iter().filter(|(_, probed)| !**probed);
    for (right, _) in commands_without {
        let is_of_command = all
            .iter()
            .any(|own| own.kind == CapabilityKind::Command && own.rights_by_input.contains(right));
        if is_of_command {
            wrong.push(format!("{right:?}: ни у одной команды нет пробы"));
        }
    }
    assert!(wrong.is_empty(), "начато без права:\n{}", wrong.join("\n"));
}

/// Даёт программе чёрный ящик со своим журналом: окно проверок его не заводит.
fn write_journal(bench: &mut Bench) {
    let recorder = BlackBoxSettings::default().recorder(None);
    let journal = Recorder::new(recorder.rings()).expect("журнал заведён");
    let app = bench.window.app();
    app.black_box = BlackBox::on(journal, recorder);
    app.engine_ports.follow(&app.black_box);
}

/// Настоящий журнал программы, а не заглушка: с правом читается, без него — отказ с именем права.
#[test]
fn the_real_journal_closes_with_its_right() {
    let mut bench = Bench::new();
    write_journal(&mut bench);
    let host = host(&mut bench);
    let session = host.session();
    let (all, _) = session.capabilities();
    let journal = all.iter().find(|own| own.id == "diagnostics.journal");
    let journal = journal.expect("у программы есть журнал");
    let folder = bench.folder.path().display().to_string();
    let (connector, link) = probe(&host, &folder);
    let known = known(&host, link);
    assert_eq!(refusal(&host, link, request(journal, 1, known)), None);
    host.set_rights(
        &connector,
        everything_but(&host, &folder, &[Right::ReadDeep]),
    );
    let refused = refusal(&host, link, request(journal, 2, known));
    let named = refused.and_then(|refusal| refusal.missing_right);
    assert_eq!(named, Some(Right::ReadDeep));
}
