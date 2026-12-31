//! Матрица «право × действие» по реестру живой программы: всё, что она объявляет, без своего права не начать. Новое действие без
//! строки здесь и право, снятое с действия, делают проверку красной.
use super::*;
use protocol::{
    Action, Capability, EventNumber, OperationId, Read, Refusal, Request, RequestId, Revision,
    Variant, VariantId,
};
use std::collections::BTreeMap;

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
    ("settings.set", &[Right::ChangeSettings]),
    ("settings.reset", &[Right::ChangeSettings]),
    ("shelf.put", &[Right::ChangeShelves]),
    ("shelf.rename", &[Right::ChangeShelves]),
    ("shelf.remove", &[Right::ChangeShelves]),
    ("shelf.import", &[Right::ChangeShelves]),
    ("shelf.export", &[Right::ChangeShelves]),
    ("window.point_at", &[Right::ControlPlayback]),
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
    ("models.list", &[Right::ReadTelemetry]),
    ("settings.list", &[Right::ReadSettings]),
    ("settings.get", &[Right::ReadSettings]),
    ("shelf.list", &[Right::ReadContent]),
    ("shelf.get", &[Right::ReadContent]),
    ("window.state", &[Right::ReadProject]),
    ("preview.shown", &[Right::ReadProject]),
    ("player.levels", &[Right::ReadSound]),
    ("window.notice", &[Right::ReadProject]),
];

/// Свою работу отменяет тот, кто её заказал: права на это не нужно, чужую отменяет только владелец.
const WITHOUT_RIGHTS: &[&str] = &["job.cancel"];

fn host(bench: &mut Bench) -> Host {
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
    let mut wrong = Vec::new();
    for capability in all {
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
