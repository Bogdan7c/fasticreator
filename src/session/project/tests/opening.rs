//! Ответ о смене проекта называет именно свою смену, даже когда человек успел открыть третий проект раньше, чем ответ составили.
use super::*;
use crate::{
    editor::FamilyEdit,
    model::{
        beside::{Beside, Side},
        ids::ClipId,
        project::ClipSpec,
        time::TimeRange,
    },
};
use protocol::{EventNumber, ProjectOpened, Situation, VariantId};

/// Меняет проект, как служба, и тут же, до ответа клиенту, человек открывает свой.
struct PersonIsQuicker {
    own: ReplacesItself,
    home: ProjectHome,
    /// Что человек откроет и где.
    then: Mutex<Option<(WeakHost, PathBuf)>>,
}

impl ReplacesProject for PersonIsQuicker {
    fn replace(&self, next: Next, leaving: Leaving) -> Result<(), Refusal> {
        self.own.replace(next, leaving)?;
        let waiting = self.then.lock().unwrap().take();
        if let Some((host, path)) = waiting {
            let host = host.upgrade().unwrap();
            let third = Next::File(Box::new(self.home.read(path).unwrap()));
            self.home
                .replace(&host, third, host.parting_with_all())
                .unwrap();
        }
        Ok(())
    }
}

impl Desk {
    fn now_open(&self) -> Situation {
        let answer = self
            .session
            .handle(self.guest, RequestId(0), Request::Situation);
        let ServerMessage::Situation { situation, .. } = answer else {
            panic!("ответ не об обстановке: {answer:?}");
        };
        *situation
    }

    fn save_having_seen(&self, seen: EventNumber) -> ServerMessage {
        let request = Request::Act(Action {
            operation: OperationId::new(format!("save-after-{}", seen.0)).unwrap(),
            seen: Some(seen),
            action: SAVE.to_owned(),
            input: Value::Null,
        });
        self.session.handle(self.guest, RequestId(1), request)
    }
}

#[test]
fn the_answer_names_its_own_switch_and_not_a_later_one() {
    let home = ProjectHome::default();
    let replaces = Arc::new(PersonIsQuicker {
        own: ReplacesItself::new(home.clone()),
        home: home.clone(),
        then: Mutex::default(),
    });
    let desk = Desk::with(home, replaces.clone());
    replaces.own.serve(&desk.host);
    let [mine, theirs] = ["mine.fcreator", "theirs.fcreator"].map(|name| {
        let path = desk.file(name);
        desk.act(SAVE_AS, json!({ "path": path })).unwrap();
        path
    });
    let before = std::fs::read(&theirs).unwrap();
    *replaces.then.lock().unwrap() = Some((desk.host.weak(), theirs.clone()));

    let opened = desk.act(OPEN, json!({ "path": mine })).unwrap();

    let opened: ProjectOpened = serde_json::from_value(opened).unwrap();
    let now = desk.now_open();
    assert!(opened.event < now.event, "{opened:?}, {}", now.event.0);
    assert_ne!(opened.project, now.project, "открыт уже третий");
    // Правка человека, которой в его файле нет: записать её мог бы только чужой `project.save`.
    desk.mark(3.0);
    let ServerMessage::Refused { refusal, .. } = desk.save_having_seen(opened.event) else {
        panic!("дело о своём проекте легло в чужой");
    };
    assert_eq!(refusal.reason.as_deref(), Some(reasons::PROJECT_REPLACED));
    assert_eq!(std::fs::read(&theirs).unwrap(), before, "чужой файл цел");
}

/// Обычное открытие: названное в ответе число годится сразу.
#[test]
fn the_named_event_is_good_for_the_next_action() {
    let desk = Desk::of_service();
    let film = desk.file("film.fcreator");
    desk.act(SAVE_AS, json!({ "path": film })).unwrap();
    for (action, input) in [(NEW, json!({})), (OPEN, json!({ "path": film }))] {
        let opened = desk.act(action, input).unwrap();
        let opened: ProjectOpened = serde_json::from_value(opened).unwrap();
        assert_eq!(opened.project, desk.now_open().project);
        let saved = desk.save_having_seen(opened.event);
        // У нового проекта файла нет: отказ об этом, а не о смене проекта.
        match saved {
            ServerMessage::Done { .. } => assert_eq!(action, OPEN),
            ServerMessage::Refused { refusal, .. } => {
                assert_eq!(refusal.reason.as_deref(), Some(reasons::PROJECT_NOT_NAMED));
            }
            other => panic!("ответ не о действии: {other:?}"),
        }
    }
}

/// Двое стоят друг за другом: так редактор связать не даст, а в файле бывает что угодно. Кого отпустили, называет сам ответ, и ядро помнит об этом, пока
/// проект открыт.
#[test]
fn the_answer_names_those_whose_ties_were_let_go() {
    let desk = Desk::of_service();
    let range = TimeRange::new(Time::ZERO, Time::try_from_secs_f64(3.0).unwrap()).unwrap();
    let apply = |command| {
        let applied = desk.session.apply(desk.owner, Place::MAIN, command);
        applied.unwrap()
    };
    let [first, second] = ["First", "Second"].map(|name| {
        let spec = ClipSpec::text(name, name, range);
        apply(EditorCommand::ConnectClip { spec });
        let view = desk.session.view(desk.owner).unwrap();
        let clips = view
            .confirmed
            .tracks()
            .iter()
            .flat_map(|track| track.clips());
        let mut named = clips.filter(|clip| clip.name() == name);
        named.next().unwrap().id()
    });
    let beside = Some(Beside {
        pieces: vec![first],
        side: Side::Below,
        gap: 10.0,
    });
    apply(EditorCommand::Family(FamilyEdit::StandBeside {
        clip: second,
        beside,
        at: Time::ZERO,
    }));
    let [sound, circled] = ["sound.fcreator", "circled.fcreator"].map(|name| desk.file(name));
    desk.act(SAVE_AS, json!({ "path": sound })).unwrap();
    let mut file: Value = serde_json::from_slice(&std::fs::read(&sound).unwrap()).unwrap();
    let tracks = file["project"]["tracks"].as_array_mut().unwrap();
    let clips = tracks
        .iter_mut()
        .flat_map(|track| track["clips"].as_array_mut().unwrap());
    let mut clips: Vec<&mut Value> = clips.collect();
    let place = |clips: &[&mut Value], id: ClipId| {
        let found = clips.iter().position(|clip| clip["id"] == id.value());
        found.unwrap()
    };
    let (of_first, of_second) = (place(&clips, first), place(&clips, second));
    let mut back = clips[of_second]["beside"].clone();
    back["pieces"] = json!([second.value()]);
    clips[of_first]["beside"] = back;
    std::fs::write(&circled, file.to_string()).unwrap();

    let opened = desk.act(OPEN, json!({ "path": circled })).unwrap();
    let known = desk.host.frozen(desk.host.project_turn(), VariantId::MAIN);
    let known = known.unwrap();
    // Круг рвётся на одном: второй по-прежнему стоит за ним, и его связь цела.
    let [untied] = known.untied[..] else {
        panic!("{:?}", known.untied);
    };
    assert_eq!(
        opened["untied"],
        json!([format!("clip:{}", untied.value())])
    );
    let view = desk.session.view(desk.owner).unwrap();
    let stands = |clip| view.confirmed.clip(clip).unwrap().beside().is_some();
    let still: Vec<ClipId> = [first, second]
        .into_iter()
        .filter(|clip| stands(*clip))
        .collect();
    assert!(
        still.len() == 1 && still[0] != untied,
        "{still:?}, {untied:?}"
    );
    drop(view);

    let opened = desk.act(OPEN, json!({ "path": sound })).unwrap();
    assert!(opened.get("untied").is_none(), "{opened}");
}
