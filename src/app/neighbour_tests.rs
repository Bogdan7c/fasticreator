//! Рядом с окном работает другая программа: подключается своими правами, говорит только языком сообщений и правит тот же
//! проект. Окно показывает её работу, не теряет свою и отменяет только своё.
use super::editing_tests::Window;
use crate::{
    editor::{EditorAction, EditorCommand},
    model::{clip_style::StyleEdit, ids::ClipId, keyframe::StyleParameter},
};
use egui::{Key, Modifiers};
use kernel::{Arrival, DiskFiles, Link, Rights, Session, Standing};
use protocol::{
    Action, ClientKind, ClientName, ConnectorId, Decision, Edit, Grant, Greeting, OperationId,
    Receipt, Refusal, Request, RequestId, Right, Scope, ServerMessage, Situation,
};
use serde_json::json;

/// Права на файлы всегда выдают на папку, поэтому соседу названа вся файловая система.
fn anywhere(right: Right) -> Scope {
    let mut scope = Scope::default();
    if kernel::names_a_place(right) {
        let root = std::path::absolute("/").unwrap();
        scope.folders = vec![root.display().to_string()];
    }
    scope
}

/// Чужая программа: у неё есть только связь и язык.
pub(super) struct Neighbour {
    session: Session,
    link: Link,
    sent: u32,
}

impl Neighbour {
    pub(super) fn comes(window: &mut Window, rights: &[Right]) -> Self {
        let connector = ConnectorId::new("neighbour").unwrap();
        let grants = rights.iter().map(|right| Grant {
            right: *right,
            decision: Decision::Allow,
            scope: anywhere(*right),
        });
        let host = window.app().controller.host().clone();
        host.load_rights(&connector, Rights::read(&DiskFiles, grants.collect()))
            .unwrap();
        let session = host.session();
        let joined = session.connect(Arrival {
            greeting: Greeting {
                version: protocol::VERSION,
                name: ClientName::new("Neighbour").unwrap(),
                resume: None,
                deliveries: Vec::new(),
            },
            standing: Standing::Guest(connector),
            kind: ClientKind::Program,
            deliveries: Vec::new(),
        });
        let link = joined.unwrap().link;
        Self {
            session,
            link,
            sent: 0,
        }
    }

    fn situation(&self) -> Situation {
        let answer = self
            .session
            .handle(self.link, RequestId(0), Request::Situation);
        let ServerMessage::Situation { situation, .. } = answer else {
            panic!("положение дел читают всегда");
        };
        *situation
    }

    fn edits(&mut self, command: &str, input: serde_json::Value) -> Result<Receipt, Refusal> {
        self.sent += 1;
        let situation = self.situation();
        let edit = json!({
            "operation": format!("neighbour-{}", self.sent),
            "place": { "variant": 1 },
            "expected": situation.revision,
            "commands": [{ "op": command, "input": input }],
        });
        let edit: Edit = serde_json::from_value(edit).unwrap();
        match self
            .session
            .handle(self.link, RequestId(1), Request::Edit(edit))
        {
            ServerMessage::Receipt { receipt, .. } => Ok(Receipt::clone(&receipt)),
            ServerMessage::Refused { refusal, .. } => Err(refusal),
            other => panic!("ждали квитанции: {other:?}"),
        }
    }

    /// Действие вне документа.
    pub(super) fn acts(
        &mut self,
        action: &str,
        input: serde_json::Value,
    ) -> Result<serde_json::Value, Refusal> {
        self.sent += 1;
        let request = Request::Act(Action {
            operation: OperationId::new(format!("neighbour-{}", self.sent)).unwrap(),
            // Действие относится к проекту, который программа видит сейчас.
            seen: Some(self.situation().event),
            action: action.to_owned(),
            input,
        });
        match self.session.handle(self.link, RequestId(1), request) {
            ServerMessage::Done { output, .. } => Ok(output),
            ServerMessage::Refused { refusal, .. } => Err(refusal),
            other => panic!("ждали ответа: {other:?}"),
        }
    }

    fn marks(&mut self, at: &str) {
        self.edits("marker.add", json!({ "at": at })).unwrap();
    }
}

const TO_EDIT: [Right; 3] = [Right::ReadProject, Right::ReadContent, Right::EditDirectly];

fn opacity(window: &mut Window, clip: ClipId) -> f32 {
    window.app().document().clip(clip).unwrap().style().opacity
}

fn faded(clip: ClipId, opacity: f32) -> EditorCommand {
    let edits = vec![StyleEdit::Number(StyleParameter::Opacity, opacity.into())];
    EditorCommand::EditClipStyle { clip, edits }
}

fn markers(window: &mut Window) -> usize {
    window.app().document().markers().len()
}

#[test]
fn a_neighbours_edit_is_on_the_screen_with_the_next_frame() {
    let mut window = Window::new();
    let clip = window.video(0);
    window.app().state.select_clip(clip);
    let before = markers(&mut window);
    let mut neighbour = Neighbour::comes(&mut window, &TO_EDIT);
    neighbour.marks("1s");
    window.settle();
    assert_eq!(markers(&mut window), before + 1);
    assert!(
        window.app().state.is_clip_selected(clip),
        "выделение человека на месте"
    );
}

/// `Ctrl+Z` снимает последнее своё, даже если после него правил сосед.
#[test]
fn undo_takes_back_only_what_the_person_did() {
    let mut window = Window::new();
    let clip = window.video(0);
    let (whole, before) = (opacity(&mut window, clip), markers(&mut window));
    let own = EditorAction::Command(faded(clip, 40.0));
    window.app().apply_actions(vec![own]);
    let mut neighbour = Neighbour::comes(&mut window, &TO_EDIT);
    neighbour.marks("1s");
    window.settle();
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(opacity(&mut window, clip), whole);
    assert_eq!(markers(&mut window), before + 1, "чужое осталось");
    assert!(!window.app().controller.can_undo());
}

/// Кадр обрезают, а сосед правит: его работа видна сразу, рука не сбивается, и принятое ложится рядом.
#[test]
fn a_neighbour_does_not_push_the_hand() {
    let mut window = Window::new();
    let clip = window.video(0);
    let before = markers(&mut window);
    let mut neighbour = Neighbour::comes(&mut window, &TO_EDIT);
    window.app().state.select_clip(clip);
    // Обрезка держит жест открытым и без нажатой кнопки мыши.
    window.press(Modifiers::SHIFT, Key::C);
    let fade = |window: &mut Window, opacity| {
        let command = EditorAction::Command(faded(clip, opacity));
        window.app().apply_actions(vec![command]);
    };
    fade(&mut window, 40.0);
    neighbour.marks("1s");
    window.settle();
    assert!(window.app().controller.gesture_active());
    assert_eq!(opacity(&mut window, clip), 40.0);
    assert_eq!(markers(&mut window), before + 1);
    fade(&mut window, 30.0);
    window.press(Modifiers::NONE, Key::Enter);
    let app = window.app();
    assert!(!app.controller.gesture_active());
    let confirmed = app.controller.confirmed_document();
    assert_eq!(confirmed.clip(clip).unwrap().style().opacity, 30.0);
    assert_eq!(confirmed.markers().len(), before + 1);
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(opacity(&mut window, clip), 100.0);
    assert_eq!(markers(&mut window), before + 1, "отменилось только своё");
}

/// Клип, который человек держит, сосед удалил: рука пуста, окно говорит почему, а не падает и не воскрешает клип.
#[test]
fn a_clip_taken_from_under_the_hand_is_explained() {
    let mut window = Window::new();
    let clip = window.video(0);
    window.app().state.select_clip(clip);
    let mut neighbour = Neighbour::comes(&mut window, &TO_EDIT);
    window.press(Modifiers::SHIFT, Key::C);
    let own = EditorAction::Command(faded(clip, 40.0));
    window.app().apply_actions(vec![own]);
    assert!(window.app().controller.gesture_active());
    let number = clip.value();
    neighbour
        .edits(
            "clip.delete",
            json!({ "clips": [format!("clip:{number}")] }),
        )
        .unwrap();
    window.settle();
    let app = window.app();
    assert!(app.document().clip(clip).is_none());
    assert!(!app.state.is_clip_selected(clip));
    let told = app.state.last_notice.as_deref();
    assert_eq!(told, Some("The selected clip no longer exists."));
    app.apply_actions(vec![EditorAction::CommitGesture]);
    assert!(app.document().clip(clip).is_none());
    assert!(!app.controller.gesture_active());
    assert!(!app.controller.can_undo(), "своего шага не появилось");
}

/// Соседу, которому разрешили только смотреть, проект не поменять.
#[test]
fn a_neighbour_without_the_right_changes_nothing() {
    let mut window = Window::new();
    let before = window.app().controller.revision();
    let mut neighbour = Neighbour::comes(&mut window, &TO_EDIT[..2]);
    let refusal = neighbour.edits("marker.add", json!({ "at": "1s" }));
    assert_eq!(refusal.unwrap_err().code, protocol::RefusalCode::Forbidden);
    window.settle();
    assert_eq!(window.app().controller.revision(), before);
}
