//! Где в окне делают действие: программа узнаёт это с экрана, а человеку показывает, куда нажать. Сама она при этом ничего не открывает и не выбирает.
use super::*;
use crate::{model::project::TrackState, workspace::PanelId};
use egui::Context;
use kernel::reasons;
use operations::reasons as language;
use protocol::{
    Refusal,
    window::{ControlKind, FindControls, FoundControls},
};

/// Делают это во многих местах: ползунками, кнопкой на полосе и рукой на кадре.
const LOOK: &str = "clip.set_look";
/// Делают только в инспекторе.
const BLUR: &str = "clip.set_blur";

fn wanted(operation: &str, object: Option<ClipId>) -> FindControls {
    FindControls {
        operation: operation.to_owned(),
        object: object.map(clip),
        panel: None,
    }
}

impl Desk {
    fn find_as(&mut self, client: &Client, find: &FindControls) -> Result<FoundControls, Error> {
        let (client, find) = (client.clone(), find.clone());
        self.queued(move |_| client.controls(&find), |_| ())
    }

    fn find(&mut self, operation: &str, object: Option<ClipId>) -> FoundControls {
        let client = self.client.clone();
        self.find_as(&client, &wanted(operation, object)).unwrap()
    }

    fn choose(&mut self, own: ClipId) {
        self.app().state.select_clip(own);
        self.window().settle();
    }

    fn open_tab(&mut self, label: &str) {
        self.window().click(label);
        self.window().settle();
    }

    /// Причина, по которой управления не видно, и где оно бывает.
    fn hidden(&mut self, operation: &str, object: Option<ClipId>) -> (Refusal, Vec<String>) {
        let found = self.find(operation, object);
        assert!(found.shown.is_empty(), "{:?}", found.shown);
        let hidden = found.hidden.expect("причина названа");
        (hidden.because, hidden.panels)
    }
}

fn lock_track_of(desk: &mut Desk, own: ClipId) {
    let mut tracks = desk.app().document().tracks().iter();
    let track = tracks.find(|track| track.clips().iter().any(|clip| clip.id() == own));
    let track = track.expect("клип на дорожке").id();
    let state = TrackState::Lock(true);
    desk.run(EditorCommand::SetTrackState { track, state });
}

fn reason(refusal: &Refusal) -> &str {
    refusal.reason.as_deref().unwrap_or_default()
}

/// Ползунок непрозрачности названного клипа, там, где его видит человек.
#[test]
fn a_control_is_found_where_the_person_sees_it() {
    let mut desk = Desk::new();
    let (own, other) = (desk.video(0), desk.video(1));
    desk.choose(own);
    let before = uncounted(desk.state());
    let found = desk.find(LOOK, Some(own));
    assert_eq!(found.hidden, None);
    let mut shown = found.shown.iter();
    let slider = shown.find(|control| {
        control.label.as_deref() == Some("Opacity") && control.kind == ControlKind::Slider
    });
    let slider = slider.expect("ползунок на экране");
    assert_eq!(slider.panel.as_deref(), Some("inspector/video"));
    assert!(slider.objects.contains(&clip(own)) && slider.is_enabled);
    // Инспектор показывает выбранный клип, и о соседе в нём не сказано ничего.
    let in_inspector = |found: &FoundControls| {
        let mut shown = found.shown.iter();
        shown.any(|control| control.panel.as_deref() == Some("inspector/video"))
    };
    assert!(in_inspector(&found));
    assert!(!in_inspector(&desk.find(LOOK, Some(other))));
    assert_eq!(uncounted(desk.state()), before, "вопрос ничего не меняет");
}

/// Причины у окна и у программы одни: чего нельзя сделать, того и не видно, и сказано это теми же словами.
#[test]
fn what_cannot_be_done_says_why() {
    let mut desk = Desk::new();
    let own = desk.video(0);
    let (because, panels) = desk.hidden(BLUR, None);
    assert_eq!(
        reason(&because),
        language::TARGET_MISSING,
        "не выбрано ничего"
    );
    assert_eq!(panels.first().map(String::as_str), Some("inspector/video"));

    lock_track_of(&mut desk, own);
    let (because, _) = desk.hidden(BLUR, Some(own));
    assert_eq!(reason(&because), language::TRACK_LOCKED);
}

/// Сделать можно, а раздел закрыт: сказано, какой.
#[test]
fn a_closed_panel_is_named() {
    let mut desk = Desk::new();
    let own = desk.video(0);
    desk.choose(own);
    desk.app().workspace.toggle_panel(PanelId::Inspector);
    desk.window().settle();
    let (because, panels) = desk.hidden(BLUR, Some(own));
    assert_eq!(reason(&because), reasons::WINDOW_CONTROL_HIDDEN);
    assert!(panels.iter().any(|own| own == "inspector/video"));
}

#[test]
fn a_deed_of_programs_has_no_control() {
    let mut desk = Desk::new();
    let (because, panels) = desk.hidden("edit.group", None);
    assert_eq!(reason(&because), reasons::WINDOW_NO_CONTROL);
    assert!(panels.is_empty());
    let refused = desk.refused(
        "window.point_at",
        json!({ "at": { "control": { "operation": "edit.group" } } }),
    );
    assert_eq!(refused, reasons::WINDOW_NO_CONTROL);

    let client = desk.client.clone();
    let unknown = desk.find_as(&client, &wanted("clip.dance", None));
    let unknown = unknown.unwrap_err();
    assert_eq!(reason(unknown.refusal().unwrap()), reasons::ACTION_UNKNOWN);
}

/// Ошиблись панелью — так и сказано, и где искать, тоже: действие ведь в окне есть.
#[test]
fn a_wrong_panel_is_not_a_missing_control() {
    let mut desk = Desk::new();
    let own = desk.video(0);
    desk.choose(own);
    let find = FindControls {
        panel: Some("inspector/audio".to_owned()),
        ..wanted(BLUR, Some(own))
    };
    let client = desk.client.clone();
    let hidden = desk.find_as(&client, &find).unwrap().hidden.unwrap();
    assert_eq!(reason(&hidden.because), reasons::WINDOW_NOT_IN_PANEL);
    assert_eq!(hidden.panels, ["inspector/video"]);
    let refused = desk.refused("window.point_at", json!({ "at": { "control": find } }));
    assert_eq!(refused, reasons::WINDOW_NOT_IN_PANEL);
}

/// Подпись бывает и чужим словом: именем клипа. Кому содержимое закрыто, тот её не читает.
#[test]
fn a_label_is_content() {
    let mut desk = Desk::new();
    let own = desk.video(0);
    desk.choose(own);
    let blind = desk.bench.guest("Blind", vec![grant(Right::ReadProject)]);
    let found = desk.find_as(&blind, &wanted(LOOK, Some(own))).unwrap();
    assert!(!found.shown.is_empty());
    assert!(found.shown.iter().all(|control| control.label.is_none()));
}

/// Программа указывает на управление закрытой вкладки. Открывает её человек, кнопкой Show, и видит рамку; выбранное остаётся выбранным, а монтаж — прежним.
#[test]
fn a_pointed_control_is_opened_by_the_person() {
    let mut desk = Desk::new();
    let own = desk.video(0);
    desk.choose(own);
    desk.open_tab("Info");
    let before = everything_but_time(desk.app());
    let at = json!({ "operation": LOOK, "object": clip(own), "panel": "inspector/video" });
    let at = json!({ "control": at });
    desk.point(at, "make it see-through");
    assert_eq!(
        everything_but_time(desk.app()),
        before,
        "пока только подпись"
    );
    assert!(!desk.is_shown("Opacity"));
    let title = |desk: &mut Desk| desk.app().state.pointing.shown().unwrap().title.clone();
    assert_eq!(title(&mut desk), "a control in Inspector › Video");

    desk.window().click("Show");
    desk.window().settle();
    assert!(desk.is_shown("Opacity"), "вкладка открыта");
    assert_eq!(desk.state().chosen.clips, [clip(own)]);
    assert!(title(&mut desk).ends_with(" in Inspector › Video"));
    assert!(
        title(&mut desk).starts_with('“'),
        "названо подписью: {}",
        title(&mut desk)
    );
    let document = desk.app().document().clone();

    desk.done("window.point_at", json!({ "at": "nothing" }));
    desk.window().settle();
    assert!(desk.app().state.pointing.is_empty());
    assert!(desk.app().document().is_same(&document));
}

/// На кадре и на полосе кнопок то же делают и сейчас: не назвали панель — обводят то, что уже видно.
#[test]
fn what_is_already_seen_is_outlined_at_once() {
    let mut desk = Desk::new();
    let own = desk.video(0);
    desk.choose(own);
    desk.open_tab("Info");
    let at = json!({ "control": { "operation": LOOK, "object": clip(own) } });
    desk.point(at, "drag it");
    let title = desk.app().state.pointing.shown().unwrap().title.clone();
    assert_eq!(title, "“Project frame” in Viewer");
}

/// Показать нечего — об этом и говорят, теми же словами, что и о самом действии.
#[test]
fn nobody_is_sent_to_a_control_that_cannot_work() {
    let mut desk = Desk::new();
    let own = desk.video(0);
    lock_track_of(&mut desk, own);
    let at = json!({ "at": { "control": { "operation": LOOK, "object": clip(own) } } });
    assert_eq!(desk.refused("window.point_at", at), language::TRACK_LOCKED);
    assert!(desk.app().state.pointing.is_empty());
}

/// В настоящем окне дерева доступности никто не ждёт. Строят его ровно тогда, когда спросили, и после ответа больше не строят.
#[test]
fn the_tree_is_built_only_for_a_question() {
    let mut window = Window::new();
    let app = window.app();
    let context = Context::default();
    let draw = |app: &mut EditorApp| {
        let mut output = context.run_ui(egui::RawInput::default(), |ui| app.compose(ui));
        output.textures_delta.clear();
        output.platform_output.accesskit_update.is_some()
    };
    assert!(!draw(app), "спросить ещё не успели");
    let errands = app.errands.clone();
    let place = operations::place_name(app.controller.place(), app.controller.variant());
    let project = app.controller.host().project_turn();
    let found = std::thread::scope(|scope| {
        let asking = scope.spawn(|| errands.ask_where(wanted("clip.move", None), project, place));
        let until = Instant::now() + PATIENCE;
        while errands.waiting() == 0 {
            assert!(Instant::now() < until, "просьба не дошла");
        }
        let built: Vec<bool> = (0..4).map(|_| draw(app)).collect();
        assert_eq!(built, [false, true, false, false]);
        asking.join().unwrap().unwrap()
    });
    assert!(!found.shown.is_empty(), "клипы лежат на дорожках");
}

/// Окно свернули сразу после вопроса: следующего кадра не будет, и спросивший узнаёт об этом по сроку.
#[test]
fn a_window_without_frames_refuses_in_time() {
    let mut window = Window::new();
    let app = window.app();
    let errands = crate::session::project::Errands::for_tests(Duration::from_millis(50));
    let place = operations::place_name(app.controller.place(), app.controller.variant());
    let project = app.controller.host().project_turn();
    let late = errands.ask_where(wanted("clip.move", None), project, place);
    assert_eq!(reason(&late.unwrap_err()), reasons::WINDOW_BUSY);
    assert_eq!(errands.waiting(), 0, "опоздавший вопрос снят");
}
