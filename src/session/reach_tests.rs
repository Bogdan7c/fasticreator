//! На что действует каждая способность программы: на одну ветку или на всё сразу.
//!
//! Гость здесь имеет все права, но только в своей ветке, и стоит в ней. Способность над одной веткой ему открыта, над всем
//! проектом — нет, что бы он ни просил. Ниже два полных списка всего, что не сам язык документа: появилась новая способность —
//! проверка упадёт, пока её не впишут в один из них, а вписать не думая, на что она действует, нельзя.
use super::*;
use crate::model::fixtures::{Fixture, FixtureId};
use crate::{
    shelves::{ShelvesHome, ShelvesPort},
    workspace::{SettingsHome, SettingsPort},
};
use kernel::{DiskFiles, Link, Rights};
use protocol::{
    Action, ActsOn, Capability, CapabilityKind, ConnectorId, Decision, Grant, OperationId, Read,
    Refusal, RefusalCode, Request, RequestId, Right, Scope, ServerMessage, VariantId,
};
use serde_json::{Value, json};

/// Всё, что меняет или показывает больше одной ветки.
const WHOLE: [&str; 53] = [
    "cache.clear",
    "cache.clips",
    "cache.forget",
    "cache.formats",
    "cache.frames",
    "cache.measure",
    "cache.progress",
    "cache.tidy",
    "cache.waiting",
    "diagnostics.capture",
    "diagnostics.captured_numbers",
    "diagnostics.captured_picture",
    "diagnostics.captured_sound",
    "diagnostics.captures",
    "diagnostics.chain",
    "diagnostics.contents",
    "diagnostics.explain",
    "diagnostics.incidents",
    "diagnostics.journal",
    "diagnostics.report",
    "diagnostics.save_report",
    "diagnostics.status",
    "effect.check",
    "effect.trials",
    "engine.cache",
    "engine.memory",
    "export.retry",
    "job.cancel",
    "models.fetch",
    "models.list",
    "physics.kept",
    "physics.move",
    "project.new",
    "project.open",
    "project.save",
    "project.save_as",
    "proxy.try",
    "settings.get",
    "settings.list",
    "settings.reset",
    "settings.set",
    "shelf.get",
    "shelf.import",
    "shelf.list",
    "shelf.remove",
    "shelf.rename",
    "speech.status",
    "speech.stop",
    "speech.transcribe",
    "voice.discard",
    "voice.find_unfinished",
    "voice.restore",
    "voice.set_aside",
];
/// Дела одной ветки или тех веток, которые клиенту и так видно. Чтения и правки документа сюда не входят: место у них названо
/// всегда.
const ONE_VARIANT: [&str; 58] = [
    "cache.prepare",
    "captions.export",
    "color.match",
    "color.path",
    "color.scopes",
    "drawing.import",
    "drawing.problems",
    "drawing.refresh",
    "engine.physics",
    "export.list",
    "export.video",
    "graphic.rows",
    "history.list",
    "history.revert",
    "masks.cut_out",
    "masks.pick",
    "masks.progress",
    "media.import",
    "media.imports",
    "media.source.check",
    "media.source.relink",
    "media.source.renew",
    "motion.heard",
    "physics.forget",
    "physics.keep",
    "project.frame",
    "project.problems",
    "project.sound",
    "shelf.export",
    "shelf.put",
    "sound.balance",
    "sound.events",
    "sound.hear",
    "sound.measure",
    "sound.route",
    "speech.gaps",
    "speech.words",
    "stabilize.progress",
    "stabilize.study",
    "table.import",
    "table.problems",
    "table.refresh",
    "tracking.attach",
    "tracking.object.repair",
    "tracking.object.search",
    "tracking.object.track_again",
    "tracking.path",
    "tracking.surface.cover",
    "tracking.surface.progress",
    "variant.accept",
    "variant.choose",
    "variant.compare",
    "variant.list",
    "variant.make",
    "variant.remove",
    "variant.rename",
    "voice.clean",
    "voice.status",
];
/// Новой ветки ещё нет, и назвать её в выдаче нельзя: завести её можно только по праву без ограничения по веткам.
const NOT_BORN_YET: &str = "variant.make";

struct Guest {
    session: Session,
    link: Link,
    /// Событие, при котором гость знает, какой проект открыт: из приветствия. Счёт у каждого запуска начат со случайного числа.
    seen: protocol::EventNumber,
    asked: std::cell::Cell<u64>,
}

impl Guest {
    fn ask(&self, request: impl FnOnce(OperationId) -> Request) -> ServerMessage {
        let number = self.asked.get();
        self.asked.set(number + 1);
        let operation = OperationId::new(format!("ask-{number}")).unwrap();
        self.session
            .handle(self.link, RequestId(number), request(operation))
    }

    /// Просит способность в ветке `home`. Вход пустой: до него дело доходит уже после прав. Кроме тех, кому без входа нужна ещё и
    /// ветка-родитель: им названа одна и та же.
    fn use_it(&self, one: &Capability, home: VariantId) -> Result<(), Box<Refusal>> {
        let place = protocol::Place::root(home);
        let input = match one.id.as_str() {
            "variant.compare" => json!({ "with": home }),
            // Версия любая: ветка сама в себя не принимается раньше, чем до неё дойдёт.
            "variant.accept" => json!({ "from": home, "into": home, "at": 0 }),
            "variant.make" => json!({ "name": "One more", "parent": home }),
            // Одной ветки касается только то, что берут из монтажа.
            "shelf.put" => {
                json!({ "shelf": "title_styles", "name": "Mine", "from": "clip:1", "variant": home })
            }
            "shelf.export" => {
                json!({ "shelf": "effects", "from": "effect:1", "variant": home, "path": folder() })
            }
            _ => json!({}),
        };
        let answer = self.ask(|operation| match one.kind {
            CapabilityKind::Query => Request::Read(Read {
                query: one.id.clone(),
                input,
                place,
                state: Default::default(),
                at: None,
                page: None,
            }),
            CapabilityKind::Resource => Request::Acquire {
                resource: one.id.clone(),
                input,
                place,
            },
            CapabilityKind::Action | CapabilityKind::Job => {
                Request::Act(act(self.seen, operation, &one.id, input))
            }
            CapabilityKind::Command => unreachable!("правки едут пакетом"),
        });
        match answer {
            ServerMessage::Refused { refusal, .. } => Err(Box::new(refusal)),
            _ => Ok(()),
        }
    }
}

fn act(seen: protocol::EventNumber, operation: OperationId, action: &str, input: Value) -> Action {
    Action {
        operation,
        seen: Some(seen),
        action: action.to_owned(),
        input,
    }
}

/// Папка, куда гостю можно.
fn folder() -> String {
    std::env::temp_dir().display().to_string()
}

/// Программа со всем, что она умеет: и настройки, и личные полки.
fn whole_program() -> Host {
    let film = Fixture::load(FixtureId::MixedMedia).into_project();
    let errands = Arc::<project::Errands>::default();
    let actions = ProjectActions::new(ProjectHome::default(), errands);
    let shelves = ShelvesHome::in_memory();
    let settings = Arc::new(SettingsPort::new(SettingsHome::in_memory()));
    let program = ProgramPorts::of(settings).and(Arc::new(ShelvesPort::new(shelves.clone())));
    let host = start(
        Opened::new(film),
        &ClientSettings::default(),
        HistoryLimits::default(),
        Arc::new(actions),
        &EnginePorts::absent(works::fake::settings()).unwrap(),
        program,
    );
    let host = host.unwrap();
    shelves.serve(&host);
    host
}

/// Гость со всеми правами, но только в своей ветке.
fn guest_at_home(host: &Host) -> (Guest, VariantId) {
    let session = host.session();
    let connector = ConnectorId::new("helper").unwrap();
    let allow = |rights: &[Right], variants: &[VariantId]| {
        let rights = rights.iter().map(|right| Grant {
            right: *right,
            decision: Decision::Allow,
            // Файлы ни в какой ветке не лежат: им называют папку.
            scope: match right {
                Right::ReadFiles | Right::WriteFiles => Scope {
                    folders: vec![folder()],
                    ..Scope::default()
                },
                _ => Scope {
                    variants: variants.to_vec(),
                    ..Scope::default()
                },
            },
        });
        let rights = host.signed(rights.collect());
        host.set_rights(&connector, Rights::read(&DiskFiles, rights));
    };
    allow(&[Right::ReadProject, Right::EditOwnVariant], &[]);
    let joined = session.connect(Arrival {
        greeting: Greeting {
            version: protocol::VERSION,
            name: ClientName::new("Helper").unwrap(),
            resume: None,
            deliveries: Vec::new(),
        },
        standing: Standing::Guest(connector.clone()),
        kind: ClientKind::Program,
        deliveries: Vec::new(),
    });
    let joined = joined.unwrap();
    let guest = Guest {
        session: session.clone(),
        link: joined.link,
        seen: joined.welcome.event,
        asked: Default::default(),
    };
    let made = guest.ask(|operation| {
        Request::Act(act(
            guest.seen,
            operation,
            "variant.make",
            json!({ "name": "Mine" }),
        ))
    });
    assert!(matches!(made, ServerMessage::Done { .. }), "{made:?}");
    let home = VariantId(2);
    let stood = guest.ask(|operation| {
        Request::Act(act(
            guest.seen,
            operation,
            "variant.choose",
            json!({ "variant": home }),
        ))
    });
    assert!(matches!(stood, ServerMessage::Done { .. }), "{stood:?}");
    // Всё, что можно дать, но только в этой ветке.
    allow(Right::ALL, &[home]);
    (guest, home)
}

/// Личные полки у всех веток одни. Права в своей ветке хватает, чтобы взять оттуда вещь, а вот прислать на полку своё или отдать с неё
/// чужое — нет, какую бы ветку при этом ни назвали.
#[test]
fn a_right_to_one_branch_does_not_open_the_shelves() {
    let host = whole_program();
    let (guest, home) = guest_at_home(&host);
    let ask = |action: &str, input: Value| {
        let answer = guest.ask(|operation| Request::Act(act(guest.seen, operation, action, input)));
        match answer {
            ServerMessage::Refused { refusal, .. } => refusal.code,
            other => panic!("на полках ничего нет: {other:?}"),
        }
    };
    let sent = json!({ "shelf": "curves", "name": "Mine", "content": "hold", "variant": home });
    assert_eq!(ask("shelf.put", sent), RefusalCode::Forbidden);
    let out = json!({ "shelf": "curves", "name": "Theirs", "variant": home, "path": folder() });
    assert_eq!(ask("shelf.export", out), RefusalCode::Forbidden);
    // Взятого в проекте нет, и отказ различает, пустили ли искать.
    let taken = |action, variant| {
        let input = match action {
            "shelf.put" => {
                json!({ "shelf": "title_styles", "name": "Mine", "from": "clip:4000000000", "variant": variant })
            }
            _ => json!({
                "shelf": "effects", "from": "effect:4000000000", "variant": variant, "path": folder(),
            }),
        };
        ask(action, input)
    };
    for action in ["shelf.put", "shelf.export"] {
        assert_eq!(taken(action, home), RefusalCode::NotFound, "{action}");
        let of_another = taken(action, VariantId::MAIN);
        assert_eq!(of_another, RefusalCode::Forbidden, "{action}");
    }
}

#[test]
fn a_right_to_one_branch_opens_only_what_acts_on_one_branch() {
    let host = whole_program();
    let session = host.session();
    let owner = connect_window(&session).unwrap().link;
    let (guest, home) = guest_at_home(&host);
    let before = session.view(owner).unwrap();

    let (list, _) = session.capabilities();
    let of_document = operations::capabilities();
    let is_of_document = |id: &str| of_document.iter().any(|own| own.id == id);
    let (mut whole, mut one_variant): (Vec<&str>, Vec<&str>) = Default::default();
    for one in list {
        if one.kind == CapabilityKind::Command {
            assert_eq!(
                one.acts_on,
                ActsOn::OneVariant,
                "{}: правка едет в одну ветку",
                one.id
            );
            continue;
        }
        let refusal = guest.use_it(one, home).err();
        let is_closed = refusal
            .as_ref()
            .is_some_and(|refusal| refusal.code == RefusalCode::Forbidden);
        let is_whole = one.acts_on == ActsOn::Whole;
        let is_unborn = one.id == NOT_BORN_YET;
        // Свою работу останавливает любой, и права на это не спрашивают.
        let is_free = one.rights.is_empty();
        let is_expected = (is_whole && !is_free) || is_unborn;
        assert_eq!(is_closed, is_expected, "{}: {refusal:?}", one.id);
        if is_whole {
            whole.push(&one.id);
        } else if !is_of_document(&one.id) {
            one_variant.push(&one.id);
        }
    }
    whole.sort_unstable();
    one_variant.sort_unstable();
    assert_eq!(whole, WHOLE);
    assert_eq!(one_variant, ONE_VARIANT);
    let after = session.view(owner).unwrap();
    assert_eq!(
        (after.project, after.revision),
        (before.project, before.revision)
    );
}
