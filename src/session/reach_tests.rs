//! На что действует каждая способность программы: на одну ветку или на всё сразу.
//!
//! Гость здесь имеет все права, но только в своей ветке, и стоит в ней. Способность над одной веткой ему открыта, над всем
//! проектом — нет, что бы он ни просил. Ниже два полных списка всего, что не сам язык документа: появилась новая способность —
//! проверка упадёт, пока её не впишут в один из них, а вписать не думая, на что она действует, нельзя.
use super::*;
use crate::model::fixtures::{Fixture, FixtureId};
use kernel::{DiskFiles, Link, Rights};
use protocol::{
    Action, ActsOn, Capability, CapabilityKind, ConnectorId, Decision, Grant, OperationId, Read,
    Refusal, RefusalCode, Request, RequestId, Right, Scope, ServerMessage, VariantId,
};
use serde_json::{Value, json};

/// Всё, что меняет или показывает больше одной ветки.
const WHOLE: [&str; 14] = [
    "diagnostics.explain",
    "diagnostics.incidents",
    "diagnostics.journal",
    "diagnostics.report",
    "diagnostics.status",
    "engine.cache",
    "engine.memory",
    "job.cancel",
    "models.fetch",
    "models.list",
    "project.new",
    "project.open",
    "project.save",
    "project.save_as",
];
/// Дела одной ветки или тех веток, которые клиенту и так видно. Чтения и правки документа сюда не входят: место у них названо
/// всегда.
const ONE_VARIANT: [&str; 15] = [
    "engine.physics",
    "export.video",
    "history.list",
    "history.revert",
    "media.source.relink",
    "project.frame",
    "project.sound",
    "sound.balance",
    "variant.accept",
    "variant.choose",
    "variant.compare",
    "variant.list",
    "variant.make",
    "variant.remove",
    "variant.rename",
];
/// Новой ветки ещё нет, и назвать её в выдаче нельзя: завести её можно только по праву без ограничения по веткам.
const NOT_BORN_YET: &str = "variant.make";

struct Guest {
    session: Session,
    link: Link,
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
            "variant.accept" => json!({ "from": home, "into": home }),
            "variant.make" => json!({ "name": "One more", "parent": home }),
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
                Request::Act(act(operation, &one.id, input))
            }
            CapabilityKind::Command => unreachable!("правки едут пакетом"),
        });
        match answer {
            ServerMessage::Refused { refusal, .. } => Err(Box::new(refusal)),
            _ => Ok(()),
        }
    }
}

fn act(operation: OperationId, action: &str, input: Value) -> Action {
    Action {
        operation,
        seen: Some(protocol::EventNumber(0)),
        action: action.to_owned(),
        input,
    }
}

#[test]
fn a_right_to_one_branch_opens_only_what_acts_on_one_branch() {
    let film = Fixture::load(FixtureId::MixedMedia).into_project();
    let host = open(film, &ClientSettings::default(), HistoryLimits::default()).unwrap();
    let session = host.session();
    let owner = connect_window(&session).unwrap().link;
    let connector = ConnectorId::new("helper").unwrap();
    let allow = |rights: &[Right], variants: &[VariantId]| {
        let rights = rights.iter().map(|right| Grant {
            right: *right,
            decision: Decision::Allow,
            scope: Scope {
                variants: variants.to_vec(),
                ..Scope::default()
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
    let guest = Guest {
        session: session.clone(),
        link: joined.unwrap().link,
        asked: Default::default(),
    };
    let made = guest
        .ask(|operation| Request::Act(act(operation, "variant.make", json!({ "name": "Mine" }))));
    assert!(matches!(made, ServerMessage::Done { .. }), "{made:?}");
    let home = VariantId(2);
    let stood = guest.ask(|operation| {
        Request::Act(act(operation, "variant.choose", json!({ "variant": home })))
    });
    assert!(matches!(stood, ServerMessage::Done { .. }), "{stood:?}");
    // Всё, что можно дать, но только в этой ветке.
    allow(Right::ALL, &[home]);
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
