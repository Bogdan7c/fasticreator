//! Порт полок рядом с проектом: чья вещь, из какого проекта и что о нём можно узнать.
use super::*;
use crate::{
    editor::EditorCommand,
    model::{
        creative::EffectPlacement,
        fixtures::{Fixture, FixtureId},
        project::Place,
    },
    session::connect_window,
    test_support::sample_effect,
};
use kernel::{AllowedFile, Arrival, DiskFiles, Link, MayLose, Opened, RealPath, Rights, Standing};
use protocol::{
    ClientId, ClientKind, ClientName, ConnectorId, Decision, Grant, Greeting, OperationId, Scope,
};

/// Взятое из монтажа берут из того монтажа, который клиент видел, поэтому без `seen` ядро такую просьбу не примет. Полке самой по себе
/// смена проекта безразлична.
#[test]
fn only_what_is_taken_from_the_montage_is_about_the_project() {
    let port = ShelvesPort::new(ShelvesHome::in_memory());
    let from = json!({ "shelf": "effects", "name": "x", "from": "effect:1", "path": "/tmp" });
    let sent = json!({ "shelf": "curves", "name": "x", "content": "hold" });
    for action in [PUT, EXPORT] {
        assert!(port.is_about_project(action, &from));
        assert!(!port.is_about_project(action, &sent));
    }
    for action in [RENAME, REMOVE, IMPORT] {
        assert!(!port.is_about_project(action, &sent));
    }
}

/// Проект, где стоит эффект, какого нет ни на полке, ни в наборе программы, и порт рядом с ним.
struct Desk {
    host: Host,
    owner: Link,
    port: ShelvesPort,
    effect: String,
    clip: String,
}

impl Desk {
    fn new() -> Self {
        let film = Fixture::load(FixtureId::MixedMedia).into_project();
        let clip = film.tracks()[0].clips()[0].id();
        let host = crate::session::open(film, &Default::default(), Default::default());
        let host = host.unwrap();
        let owner = connect_window(&host.session()).unwrap().link;
        let kind = sample_effect();
        let effect = kind.settings().unwrap().effect().id().as_str().to_owned();
        let placement = EffectPlacement::Last;
        let add = EditorCommand::AddClipEffect {
            clip,
            kind,
            placement,
        };
        host.session().apply(owner, Place::MAIN, add).unwrap();
        let home = ShelvesHome::in_memory();
        home.serve(&host);
        Self {
            host,
            owner,
            port: ShelvesPort::new(home),
            effect,
            clip: format!("clip:{}", clip.value()),
        }
    }

    fn asked_by(&self, client: ClientId) -> Asked {
        let parting = self.host.parting_with_all();
        let MayLose::Version(work) = parting.may_lose else {
            panic!("согласились на всё, что есть");
        };
        Asked {
            frozen: Vec::new(),
            client,
            operation: OperationId::new("one").unwrap(),
            project: parting.project,
            work,
            variant: VariantId::MAIN,
            files: Vec::new(),
        }
    }

    /// Чужая программа, которой открыты одни полки.
    fn stranger(&self) -> ClientId {
        let connector = ConnectorId::new("helper").unwrap();
        let grant = Grant {
            right: Right::ChangeShelves,
            decision: Decision::Allow,
            scope: Scope::default(),
        };
        self.host
            .set_rights(&connector, Rights::read(&DiskFiles, vec![grant]));
        let joined = self.host.session().connect(Arrival {
            greeting: Greeting {
                version: protocol::VERSION,
                name: ClientName::new("Helper").unwrap(),
                resume: None,
                deliveries: Vec::new(),
            },
            standing: Standing::Guest(connector),
            kind: ClientKind::Program,
            deliveries: Vec::new(),
        });
        joined.unwrap().link.client()
    }
}

fn reason(done: Result<Acted, Refusal>) -> Option<Box<str>> {
    done.err().and_then(|refusal| refusal.reason)
}

/// Набор прислали для эффекта, который есть только в самом проекте. Кому проект закрыт, тот о таком эффекте не узнаёт.
#[test]
fn a_closed_project_does_not_tell_of_its_effects_through_a_shelf() {
    let desk = Desk::new();
    let preset =
        json!({ "shelf": "effect_presets", "effect": desk.effect, "name": "Mine", "content": {} });
    let put = |client| desk.port.perform(&desk.asked_by(client), PUT, &preset);
    let unknown = operations::reasons::EFFECT_UNKNOWN;
    assert_eq!(reason(put(desk.stranger())).as_deref(), Some(unknown));
    assert_eq!(reason(put(desk.owner.client())), None);
}

/// Взять вещь просили из прежнего проекта. В новом под тем же номером стоит другое.
#[test]
fn a_thing_of_the_former_project_is_not_taken_from_the_next() {
    let desk = Desk::new();
    let asked = desk.asked_by(desk.owner.client());
    let film = Fixture::load(FixtureId::MixedMedia).into_project();
    desk.host.open(Opened::new(film)).unwrap();
    let put = json!({ "shelf": "title_styles", "name": "Mine", "from": desk.clip });
    let done = desk.port.perform(&asked, PUT, &put);
    assert_eq!(reason(done).as_deref(), Some(reasons::PROJECT_REPLACED));
    let into = std::env::temp_dir();
    let mut asked_with_folder = asked.clone();
    asked_with_folder.files.push(AllowedFile {
        right: Right::WriteFiles,
        sent: into.display().to_string(),
        real: RealPath::find(&DiskFiles, &into).unwrap(),
    });
    let out = json!({ "shelf": "effects", "from": "effect:1", "path": into });
    let done = desk.port.perform(&asked_with_folder, EXPORT, &out);
    assert_eq!(reason(done).as_deref(), Some(reasons::PROJECT_REPLACED));
    // А присланному смена проекта не мешает.
    let sent = json!({ "shelf": "curves", "name": "Mine", "content": "hold" });
    assert_eq!(reason(desk.port.perform(&asked, PUT, &sent)), None);
}
