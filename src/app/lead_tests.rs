//! Связь ручек в живом окне: от правой кнопки на ромбике до нарисованного кадра.
use super::{
    creative_tests::cut_video_app,
    editing_tests::{Window, seconds},
    motion_tests::drawn,
};
use crate::model::{
    ids::ClipId,
    keyframe::{KeyframeParameter, StyleParameter},
    lead::{Lead, LeadScale, LeadWay},
    project::{Clip, ClipSpec, MediaPlace, NewTrackPlace, Speed},
    time::{Time, TimeRange},
};
use crate::test_support::DirectEdits;
use egui::{Key, Modifiers, PointerButton, Vec2, accesskit::Role};
use egui_kittest::kittest::Queryable as _;

const SCALE: KeyframeParameter = KeyframeParameter::Style(StyleParameter::Scale);
const ROTATION: KeyframeParameter = KeyframeParameter::Style(StyleParameter::Rotation);

/// Выбранный клип растёт от 100 до 200 % за первую секунду.
struct Scene {
    window: Window,
    clip: ClipId,
}

fn scene() -> Scene {
    let (mut app, clips) = cut_video_app();
    let clip = clips[0];
    let mut project = app.document().clone();
    for (at, value) in [(0.0, 100.0), (1.0, 200.0)] {
        project
            .set_clip_keyframe(clip, SCALE, seconds(at), value)
            .unwrap();
    }
    app.replace_document(project, crate::editor::DocumentOrigin::New);
    app.state.select_clip(clip);
    let mut window = Window::new();
    *window.app() = app;
    window.settle();
    Scene { window, clip }
}

impl Scene {
    fn clip(&mut self) -> Clip {
        let clip = self.clip;
        self.window.app().document().clip(clip).unwrap().clone()
    }

    fn lead(&mut self) -> Option<Lead> {
        self.clip().lead(ROTATION).cloned()
    }

    fn click(&mut self, label: &str) {
        self.window.harness.get_by_label(label).click();
        self.window.settle();
    }

    /// Открывает список с таким показанным значением и берёт строку.
    fn choose(&mut self, shown: &str, row: &str) {
        let lists = self.window.harness.get_all_by_role(Role::ComboBox);
        let has_value = |node: &egui_kittest::Node<'_>| node.value().as_deref() == Some(shown);
        lists.into_iter().find(has_value).unwrap().click();
        self.window.settle();
        // Так же названа и сама строка ручки: у неё не кнопка.
        let role = Role::Button;
        self.window.harness.get_by_role_and_label(role, row).click();
        self.window.settle();
    }

    /// Поворот идёт за размером того же клипа.
    fn follow_scale(&mut self) {
        let diamond = "Add Rotation keyframe at the playhead";
        self.window.harness.get_by_label(diamond).click_secondary();
        self.window.settle();
        self.click("Follow another control\u{2026}");
        self.choose("Choose", "Scale");
    }
}

#[test]
fn a_control_is_linked_from_its_diamond_and_the_picture_turns() {
    let mut scene = scene();
    scene.follow_scale();
    let lead = scene.lead().unwrap();
    let LeadScale::Numbers { from, to } = lead.scale else {
        panic!("{:?}", lead.scale);
    };
    assert_eq!(from, [100.0, 200.0], "ход ведущей взят с её ключей");
    let turned = drawn(&mut scene.window, 0.5).rotation_degrees;
    assert!(
        (turned - f64::from(to[0] + to[1]) / 2.0).abs() < 0.5,
        "{turned}"
    );

    // Ручку решает ведущая: ромбика у неё нет, есть цепочка со словами.
    let harness = &scene.window.harness;
    assert!(
        harness
            .query_by_label("Add Rotation keyframe at the playhead")
            .is_none()
    );
    assert!(
        harness
            .query_by_label("Close the link of Rotation")
            .is_some()
    );

    // Один шаг назад убирает связь целиком.
    scene.window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(scene.lead(), None);
    assert_eq!(drawn(&mut scene.window, 0.5).rotation_degrees, 0.0);
}

/// «Поверх»: своё значение снова в руках, и ползунок ставит то, что просят увидеть.
#[test]
fn a_link_on_top_leaves_the_control_in_hand() {
    let mut scene = scene();
    scene.follow_scale();
    let way = scene.window.harness.get_by_label("On top");
    way.click();
    scene.window.settle();
    assert_eq!(scene.lead().unwrap().way, LeadWay::OnTop);
    let harness = &scene.window.harness;
    assert!(
        harness
            .query_by_label("Add Rotation keyframe at the playhead")
            .is_some()
    );
    scene.window.seek(0.5);
    let whole = |scene: &mut Scene| drawn(&mut scene.window, 0.5).rotation_degrees;
    let added = whole(&mut scene);
    let slider = scene
        .window
        .harness
        .get_by_role_and_label(Role::Slider, "Rotation");
    let place = slider.rect().left_center() + Vec2::new(slider.rect().width() * 0.4, 0.0);
    let button = PointerButton::Primary;
    scene.window.click_at(place, button, Modifiers::NONE);
    scene.window.settle();
    let shown = whole(&mut scene);
    let own = f64::from(scene.clip().style().rotation);
    assert!(
        (-60.0..-10.0).contains(&shown),
        "ползунок ставит видимое: {shown}"
    );
    assert!(
        (shown - added - own).abs() < 0.1,
        "{shown} = {own} + {added}"
    );
}

#[test]
fn a_link_becomes_keyframes_on_request() {
    let mut scene = scene();
    scene.follow_scale();
    let before = drawn(&mut scene.window, 0.5).rotation_degrees;
    scene.click("Turn into keyframes");
    let clip = scene.clip();
    assert!(clip.lead(ROTATION).is_none());
    assert_eq!(clip.keyframe_track(ROTATION).unwrap().keys().len(), 2);
    assert!((drawn(&mut scene.window, 0.5).rotation_degrees - before).abs() < 0.5);
}

/// Связь снимают той же строкой; своё значение ручки никто не трогал.
#[test]
fn unlinking_returns_the_own_value() {
    let mut scene = scene();
    scene.follow_scale();
    scene.click("Unlink");
    assert_eq!(scene.lead(), None);
    assert_eq!(drawn(&mut scene.window, 0.5).rotation_degrees, 0.0);
    let harness = &scene.window.harness;
    assert!(
        harness
            .query_by_label("Add Rotation keyframe at the playhead")
            .is_some()
    );
}

/// Проект сохранили и открыли: ведущая найдена заново.
#[test]
fn a_reopened_project_keeps_its_links() {
    let mut scene = scene();
    scene.follow_scale();
    let before = drawn(&mut scene.window, 0.5).rotation_degrees;
    let saved = crate::project_file::encode(scene.window.app().document()).unwrap();
    let opened = crate::project_file::decode(&saved).unwrap();
    let origin = crate::editor::DocumentOrigin::New;
    scene.window.app().replace_document(opened, origin);
    scene.window.settle();
    assert!(scene.lead().is_some());
    assert_eq!(drawn(&mut scene.window, 0.5).rotation_degrees, before);
}

/// Место клипа не ведёт само себя, поэтому сразу предложен соседний клип.
#[test]
fn a_position_is_offered_a_neighbour_at_once() {
    let mut scene = scene();
    let diamond = "Add Position keyframe at the playhead";
    scene.window.harness.get_by_label(diamond).click_secondary();
    scene.window.settle();
    scene.click("Follow another control\u{2026}");
    scene.choose("Choose", "Position");
    let clip = scene.clip();
    let lead = clip.lead(KeyframeParameter::Position).unwrap();
    assert_ne!(lead.pieces()[0].clip, clip.id());
    assert_eq!(
        lead.way,
        LeadWay::OnTop,
        "едет рядом, а не прыгает на чужое место"
    );
}

/// Первым предложен тот, кто на экране вместе с клипом: сосед по склейке касается его лишь краем,
/// хотя и стоит в монтаже выше.
#[test]
fn a_clip_seen_together_is_offered_before_a_neighbour() {
    let mut scene = scene();
    let start = scene.clip().end();
    let mut project = scene.window.app().document().clone();
    let media = project.media_sources()[0].id();
    let range = TimeRange::new(start, start.checked_add(seconds(2.0)).unwrap()).unwrap();
    let spec = ClipSpec::media("below", media, range, Time::ZERO, Speed::NORMAL);
    let place = MediaPlace::NewTrack(NewTrackPlace::Bottom);
    project.insert_media(spec, place).unwrap();
    let origin = crate::editor::DocumentOrigin::New;
    scene.window.app().replace_document(project, origin);
    // Выбран второй клип: первый кончается ровно там, где он начинается.
    scene.clip = scene.window.video(1);
    let selected = scene.clip;
    scene.window.app().state.select_clip(selected);
    scene.window.seek(start.as_secs_f64() + 0.5);
    let diamond = "Add Position keyframe at the playhead";
    scene.window.harness.get_by_label(diamond).click_secondary();
    scene.window.settle();
    scene.click("Follow another control\u{2026}");
    scene.choose("Choose", "Position");
    let leader = scene
        .clip()
        .lead(KeyframeParameter::Position)
        .unwrap()
        .pieces()[0]
        .clip;
    let document = scene.window.app().document();
    assert_eq!(document.clip(leader).unwrap().name(), "below");
}
