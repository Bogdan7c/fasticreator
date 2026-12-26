//! Разговор клиента с ядром так, как он идёт по каналу: текстом, вместе с чужими и испорченными сообщениями.
#![allow(clippy::unwrap_used)]
use protocol::*;
use serde_json::json;

fn heard(message: Value) -> ClientMessage {
    serde_json::from_value(message).unwrap()
}

/// Чужая программа пишет JSON руками, поэтому сверяется текст, а не то, что мы же и записали.
#[test]
fn a_client_written_by_hand_is_understood() {
    let hello = heard(json!({
        "type": "hello", "version": {"major": 0, "minor": 1}, "name": "Caption helper", "resume_after": 41
    }));
    let ClientMessage::Hello(greeting) = hello else {
        panic!("это приветствие");
    };
    assert!(VERSION.speaks_with(greeting.version));
    assert_eq!(greeting.resume_after, Some(EventNumber(41)));

    let edit = heard(json!({
        "type": "request", "id": 7, "do": "edit",
        "operation": "helper-7", "place": {"variant": 1}, "expected": 12,
        "commands": [
            {"op": "title.add", "input": {"text": "Hello"}, "as": "title"},
            {"op": "clip.opacity.set", "input": {"clip": {"$created": "title"}, "value": 40}}
        ]
    }));
    let ClientMessage::Request { id, request } = edit else {
        panic!("это просьба");
    };
    let Request::Edit(edit) = *request else {
        panic!("это правка");
    };
    assert_eq!((id, edit.expected), (RequestId(7), Revision(12)));
    assert_eq!(edit.place, Place::root(VariantId(1)));
    assert_eq!(edit.mode, EditMode::Apply);
    assert_eq!(edit.commands[0].created_as.as_deref(), Some("title"));
    assert_eq!(edit.commands[1].input["clip"]["$created"], "title");

    let inside = heard(json!({
        "type": "request", "id": 8, "do": "read", "query": "clips",
        "place": {"variant": 1, "sequence": {"compound": 5}}, "page": {"most": 50}
    }));
    let ClientMessage::Request { request, .. } = inside else {
        panic!("это просьба");
    };
    let Request::Read(read) = *request else {
        panic!("это чтение");
    };
    assert_eq!(read.place.sequence, Sequence::Compound(5));
    assert_eq!(read.state, DocumentState::Confirmed);
}

/// Опечатка в поле не должна пройти молча: клиент думал бы, что ограничил правку, а ядро об этом не знало.
#[test]
fn a_mistake_in_a_message_is_an_error() {
    let edit = |change: &dyn Fn(&mut Value)| {
        let mut message = json!({
            "operation": "one", "place": {"variant": 1}, "expected": 3, "commands": []
        });
        change(&mut message);
        serde_json::from_value::<Edit>(message)
    };
    assert!(edit(&|_| {}).is_ok());
    assert!(edit(&|message| message["mod"] = json!("dry_run")).is_err());
    assert!(edit(&|message| message["place"]["compound"] = json!(5)).is_err());
    assert!(edit(&|message| message["operation"] = json!("")).is_err());
    assert!(edit(&|message| message["operation"] = json!("x".repeat(129))).is_err());
    assert!(edit(&|message| message["operation"] = json!("two\nlines")).is_err());
    assert!(edit(&|message| message["expected"] = json!(-1)).is_err());
    // То же внутри общего конверта: там поля правки лежат рядом с номером просьбы.
    let wrapped = json!({
        "type": "request", "id": 1, "do": "edit", "operation": "one",
        "place": {"variant": 1}, "expected": 3, "commands": [], "mod": "dry_run"
    });
    assert!(serde_json::from_value::<ClientMessage>(wrapped).is_err());
    assert!(edit(&|message| drop(message.as_object_mut().unwrap().remove("expected"))).is_err());
}

#[test]
fn every_answer_survives_the_wire() {
    let clip = ObjectId {
        kind: ObjectKind::Clip,
        id: 9,
    };
    let operation = OperationId::new("helper-7").unwrap();
    let refusal = Refusal {
        conflicts: vec![Conflict {
            object: clip,
            property: Some("opacity".to_owned()),
            base: Some(json!(100)),
            current: Some(json!(60)),
            proposed: Some(json!(40)),
            changed_at: Revision(14),
        }],
        ..Refusal::new(RefusalCode::Conflict)
            .about(clip)
            .in_field("value")
            .with("most", 100)
    };
    let job = Job {
        id: JobId(3),
        kind: "export.video".to_owned(),
        owner: Some(ClientId(2)),
        operation: Some(operation.clone()),
        input: Some(JobInput {
            variant: VariantId(1),
            revision: Revision(14),
        }),
        after: vec![JobId(2)],
        priority: Priority::Background,
        can_cancel: true,
        outlives_client: true,
        state: JobState::Failed {
            refusal: refusal.clone(),
        },
    };
    let lease = Lease {
        id: ResourceId(4),
        variant: VariantId(1),
        revision: Revision(14),
        shape: ResourceShape::Sound {
            first_frame: -480,
            frames: 128,
            rate: 48_000,
            channels: 2,
        },
        delivery: Delivery::Raw,
        cost: CopyCost {
            on_card: 0,
            to_processor: 1,
            bytes: 1024,
        },
        is_draft: false,
        expires_in_ms: 500,
    };
    let receipt = Receipt {
        operation: operation.clone(),
        revision: Revision(15),
        mode: EditMode::Apply,
        created: vec![Named {
            name: Some("title".to_owned()),
            object: clip,
        }],
        touched: vec![Touched {
            object: clip,
            change: Change::Changed,
            properties: vec!["opacity".to_owned()],
        }],
        consequences: vec![Consequence {
            kind: "track.removed_when_empty".to_owned(),
            object: None,
        }],
        repeated: true,
        gesture: Some(GestureId(1)),
    };
    let event = |body| {
        ServerMessage::Event(Event {
            number: EventNumber(42),
            client: Some(ClientId(2)),
            operation: Some(operation.clone()),
            body,
        })
    };
    let id = RequestId(7);
    let messages = [
        ServerMessage::Receipt { id, receipt },
        ServerMessage::Refused {
            id: Some(id),
            refusal,
        },
        ServerMessage::Refused {
            id: None,
            refusal: Refusal::new(RefusalCode::Malformed),
        },
        ServerMessage::Lease { id, lease },
        ServerMessage::Gap(Gap {
            lost: 12,
            resume_after: EventNumber(40),
        }),
        event(EventBody::Job { job: Box::new(job) }),
        event(EventBody::Frame {
            variant: VariantId(1),
            revision: Revision(15),
            shown: Shown::Unknown,
            late_by_us: None,
        }),
        event(EventBody::ClientLeft),
    ];
    for message in messages {
        let text = serde_json::to_string(&message).unwrap();
        let back: ServerMessage = serde_json::from_str(&text).unwrap();
        assert_eq!(back, message, "{text}");
    }
}

/// Медленному клиенту можно не досказать, как шла работа, но нельзя скрыть, чем она кончилась.
#[test]
fn only_passing_news_can_be_thinned() {
    let job = |state| EventBody::Job {
        job: Box::new(Job {
            id: JobId(1),
            kind: "media.probe".to_owned(),
            owner: None,
            operation: None,
            input: None,
            after: Vec::new(),
            priority: Priority::Interactive,
            can_cancel: true,
            outlives_client: false,
            state,
        }),
    };
    assert!(
        job(JobState::Running {
            progress: Some(0.5)
        })
        .can_be_thinned()
    );
    for over in [
        JobState::Done { result: None },
        JobState::Outdated,
        JobState::Cancelled,
        JobState::Failed {
            refusal: Refusal::new(RefusalCode::Failed),
        },
    ] {
        assert!(!job(over).can_be_thinned());
    }
    let edited = EventBody::Edited {
        variant: VariantId(1),
        revision: Revision(2),
        label: "Move".to_owned(),
        touched: Vec::new(),
    };
    assert!(!edited.can_be_thinned());
    let new_rights = EventBody::RightsChanged { grants: Vec::new() };
    assert!(!new_rights.can_be_thinned());
}

/// Не названное право — запрет, а не вопрос и не разрешение.
#[test]
fn nothing_is_allowed_by_default() {
    assert_eq!(Decision::default(), Decision::Deny);
    let unknown = json!({"right": "read_minds", "decision": "allow"});
    assert!(serde_json::from_value::<Grant>(unknown).is_err());
    let widened =
        json!({"right": "read_files", "decision": "allow", "scope": {"folder": ["/tmp"]}});
    assert!(
        serde_json::from_value::<Grant>(widened).is_err(),
        "опечатка сняла бы ограничение"
    );
}

/// До заморозки языка меняется и младшее число.
#[test]
fn different_languages_do_not_pretend_to_agree() {
    let at = |major, minor| Version { major, minor };
    assert!(at(0, 1).speaks_with(at(0, 1)));
    assert!(!at(0, 1).speaks_with(at(0, 2)));
    assert!(at(1, 0).speaks_with(at(1, 4)));
    assert!(!at(1, 0).speaks_with(at(2, 0)));
}

/// Схема сообщений — часть контракта: по ней пишут клиента на другом языке.
#[test]
fn the_schema_tells_the_limits() {
    let schema = serde_json::to_value(schemars::schema_for!(ClientMessage)).unwrap();
    let operation = &schema["$defs"]["OperationId"];
    assert_eq!(
        (operation["type"].as_str(), operation["maxLength"].as_u64()),
        (Some("string"), Some(128))
    );
    let answers = serde_json::to_value(schemars::schema_for!(ServerMessage)).unwrap();
    assert!(answers["$defs"]["RefusalCode"].is_object());
}
