//! Запись рукой в живом окне: взяли клип или ползунок, повели под музыку времени, отпустили.
use super::{
    editing_tests::{Window, seconds},
    sound_tests::undo,
};
use crate::editor::{CopiesEdit, EditorAction, EditorCommand};
use crate::model::{
    copies::ZoneKnob,
    ids::ClipId,
    keyframe::{KeyframeParameter, StyleParameter},
    mask::MaskVector,
    project::Clip,
    sound_mix::Volume,
};
use crate::test_support::DirectEdits;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Vec2, accesskit::Role};
use egui_kittest::kittest::Queryable as _;

const POSITION: KeyframeParameter = KeyframeParameter::Position;
const OPACITY: KeyframeParameter = KeyframeParameter::Style(StyleParameter::Opacity);
const ARM: &str = "Record a movement by hand";

pub(in crate::app) struct Scene {
    pub(in crate::app) window: Window,
    pub(in crate::app) clip: ClipId,
}

pub(in crate::app) fn scene() -> Scene {
    let mut window = Window::new();
    window.harness.set_size(Vec2::new(1700.0, 1100.0));
    let clip = window.video(0);
    window.app().state.select_clip(clip);
    window.seek(1.0);
    Scene { window, clip }
}

impl Scene {
    fn clip(&self) -> &Clip {
        let document = self.window.harness.state().document();
        document.clip(self.clip).unwrap()
    }

    pub(in crate::app) fn arm(&mut self) {
        self.window.click(ARM);
    }

    fn button(&mut self, at: Pos2, pressed: bool) {
        self.window.harness.event(Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        self.window.harness.step();
    }

    /// Ведёт прижатую мышь: на каждом шаге проходит четверть секунды.
    pub(in crate::app) fn glide(
        &mut self,
        from: Pos2,
        steps: impl IntoIterator<Item = Vec2>,
    ) -> Pos2 {
        self.window.harness.event(Event::PointerMoved(from));
        self.button(from, true);
        let mut at = from;
        for step in steps {
            at += step;
            self.window.harness.event(Event::PointerMoved(at));
            self.window.harness.step();
        }
        at
    }

    pub(in crate::app) fn picture(&self) -> Pos2 {
        let stage = self.window.harness.get_by_label("Project frame").rect();
        // Мимо точки вращения, но за сам клип.
        stage.center() + Vec2::new(40.0, 40.0)
    }

    fn slider(&self, label: &str) -> egui::Rect {
        let harness = &self.window.harness;
        harness.get_by_role_and_label(Role::Slider, label).rect()
    }

    fn keys(&self, knob: KeyframeParameter) -> usize {
        let track = self.clip().keyframe_track(knob);
        track.map_or(0, |track| track.keys().len())
    }

    fn is_playing(&mut self) -> bool {
        self.window.app().state.player.is_playing()
    }

    fn playhead(&mut self) -> f64 {
        self.window.app().state.player.playhead().as_secs_f64()
    }

    fn x_at(&self, at: f64) -> f32 {
        self.clip().evaluated_style_at(seconds(at)).pos_x
    }
}

/// Клип провели по кадру: ключей горсть, путь повторяет руку, а «отменить» убирает всё разом.
#[test]
fn a_dragged_clip_records_its_path() {
    let mut scene = scene();
    let before = scene.window.app().document().clone();
    scene.arm();
    let from = scene.picture();
    let right = Vec2::new(15.0, 0.0);
    let end = scene.glide(from, [right; 8]);
    assert!(scene.is_playing(), "показ начался сам, с первым движением");
    assert!(scene.playhead() > 2.0);
    scene.button(end, false);
    scene.window.settle();

    assert!(!scene.is_playing());
    assert_eq!(scene.playhead(), 1.0, "курсор вернулся к началу дубля");
    assert!(
        (2..=5).contains(&scene.keys(POSITION)),
        "{}",
        scene.keys(POSITION)
    );
    let (start, finish) = (scene.x_at(1.0), scene.x_at(3.5));
    assert!(finish > start + 100.0, "{start} → {finish}");
    let middle = scene.x_at(2.0);
    assert!(start < middle && middle < finish);
    // Запись сработала один раз: дальше клип двигают как обычно.
    assert!(scene.window.harness.query_by_label(ARM).is_some());
    undo(&mut scene.window);
    assert_eq!(*scene.window.app().document(), before);
}

/// Любой ползунок пишется так же, и старые ключи не вырывают его из руки.
#[test]
fn a_slider_with_keys_is_recorded_over_them() {
    let mut scene = scene();
    let clip = scene.clip;
    let mut project = scene.window.app().document().clone();
    for (at, value) in [(0.0, 100.0), (2.0, 0.0), (7.5, 100.0)] {
        project
            .set_clip_keyframe(clip, OPACITY, seconds(at), value)
            .unwrap();
    }
    let origin = crate::editor::DocumentOrigin::New;
    scene.window.app().replace_document(project, origin);
    scene.window.app().state.select_clip(clip);
    scene.window.seek(1.0);
    scene.arm();
    let slider = scene.slider("Opacity");
    // Держит на семидесяти процентах, пока под рукой проходит старый ключ с нулём.
    let from = slider.left_center() + Vec2::new(slider.width() * 0.5, 0.0);
    let to = slider.width() * 0.2;
    let end = scene.glide(
        from,
        [
            Vec2::new(to, 0.0),
            Vec2::ZERO,
            Vec2::ZERO,
            Vec2::ZERO,
            Vec2::ZERO,
        ],
    );
    scene.button(end, false);
    scene.window.settle();
    let shown = |at: f64| scene.clip().evaluated_style_at(seconds(at)).opacity;
    for at in [1.5, 2.0, 2.2] {
        assert!((60.0..80.0).contains(&shown(at)), "{at}: {}", shown(at));
    }
    assert_eq!(
        (shown(0.0), shown(7.5)),
        (100.0, 100.0),
        "прежние края целы"
    );
}

/// Громкость тоже ведут рукой, слушая звук.
#[test]
fn the_volume_is_recorded_on_the_audio_clip() {
    let mut scene = scene();
    let document = scene.window.app().document();
    let sound = document.tracks().iter().flat_map(|track| track.clips());
    let sound = sound.map(Clip::id).find(|id| *id != scene.clip).unwrap();
    scene.window.app().state.select_clip(sound);
    scene.clip = sound;
    scene.window.settle();
    scene.arm();
    let slider = scene.slider("Clip volume");
    let end = scene.glide(slider.center(), [Vec2::new(-6.0, 0.0); 6]);
    scene.button(end, false);
    scene.window.settle();
    let volume = KeyframeParameter::Style(StyleParameter::Volume);
    assert!(scene.keys(volume) >= 2);
    let db =
        |at: f64| Volume::from_percent(scene.clip().evaluated_style_at(seconds(at)).volume).db();
    assert!(db(2.3) < db(1.0) - 3.0, "{} → {}", db(1.0), db(2.3));
}

/// Escape бросает дубль, а запись остаётся взведённой: можно сразу попробовать ещё раз.
#[test]
fn escape_throws_the_take_away() {
    let mut scene = scene();
    let before = scene.window.app().document().clone();
    scene.arm();
    scene.glide(scene.picture(), [Vec2::new(20.0, 0.0); 3]);
    assert!(scene.is_playing());
    scene.window.press(Modifiers::NONE, Key::Escape);
    assert_eq!(*scene.window.app().document(), before);
    assert!(!scene.is_playing());
    assert_eq!(scene.playhead(), 1.0);
    assert!(scene.window.app().state.recording.armed().is_some());
}

/// Клип кончился раньше, чем отпустили мышь: дубль записан до его края.
#[test]
fn a_take_ends_with_the_clip() {
    let mut scene = scene();
    scene.window.seek(7.0);
    scene.arm();
    let end = scene.glide(scene.picture(), [Vec2::new(10.0, 0.0); 12]);
    assert!(!scene.is_playing());
    assert!(scene.keys(POSITION) >= 2);
    let recorded = scene.clip().clone();
    scene.button(end, false);
    scene.window.settle();
    assert_eq!(*scene.clip(), recorded, "отпускание уже ничего не меняет");
}

/// Без кнопки движение остаётся обычной правкой: случайной записи не бывает.
#[test]
fn nothing_is_recorded_unarmed_or_after_another_clip_is_chosen() {
    let mut scene = scene();
    let end = scene.glide(scene.picture(), [Vec2::new(20.0, 0.0); 3]);
    assert!(!scene.is_playing());
    scene.button(end, false);
    assert_eq!(scene.keys(POSITION), 0);

    scene.arm();
    scene.window.app().state.clear_selection();
    scene.window.settle();
    assert_eq!(scene.window.app().state.recording.armed(), None);
}

/// «Stay ready» и «Back to start» — выбор человека, и он переживает перезапуск вместе с окном.
#[test]
fn the_settings_change_what_happens_after_a_take() {
    let mut scene = scene();
    scene.arm();
    scene.window.click("Show");
    for label in ["Stay ready", "Back to start"] {
        let harness = &scene.window.harness;
        // Так же названа и надпись рядом: нужен сам переключатель.
        let switch = harness.get_by_role_and_label(Role::CheckBox, label);
        switch.click();
        scene.window.settle();
    }
    let end = scene.glide(scene.picture(), [Vec2::new(20.0, 0.0); 4]);
    scene.button(end, false);
    scene.window.settle();
    assert!(scene.window.app().state.recording.armed().is_some());
    assert!(scene.playhead() > 1.5);
    let kept = scene.window.app().workspace.settings().recording;
    assert!(kept.stays_armed && !kept.returns_to_start);
}

/// Дубль записан и на диске: сохранили, открыли — движение то же.
#[test]
fn a_take_survives_the_file() {
    let mut scene = scene();
    scene.arm();
    let end = scene.glide(scene.picture(), [Vec2::new(12.0, -6.0); 6]);
    scene.button(end, false);
    scene.window.settle();
    let saved = crate::project_file::encode(scene.window.app().document()).unwrap();
    let opened = crate::project_file::decode(&saved).unwrap();
    assert_eq!(opened.clip(scene.clip).unwrap(), scene.clip());
}

/// Курсор вне клипа: записывать нечего, и кнопка говорит об этом сама.
#[test]
fn recording_waits_for_the_playhead() {
    let mut scene = scene();
    let clip = scene.clip;
    let track = scene.window.app().document().tracks()[0].id();
    let command = crate::editor::EditorCommand::MoveClip {
        clip,
        to_track: track,
        start: seconds(3.0),
    };
    scene.window.app().controller.apply(command).unwrap();
    scene.window.settle();
    let harness = &scene.window.harness;
    assert!(harness.query_by_label(ARM).is_none());
    assert!(
        harness
            .query_by_label_contains("Move the playhead inside this clip to record")
            .is_some()
    );
    scene.window.seek(4.0);
    assert!(scene.window.harness.query_by_label(ARM).is_some());
}

/// Зону копий ведут за середину прямо на кадре: пишется её место, сам клип стоит, а прежние ключи руке не
/// мешают. Кончился клип — кончился и дубль, хотя рука ещё держит зону.
#[test]
fn a_zone_led_by_hand_is_recorded() {
    let mut scene = scene();
    let clip = scene.clip;
    let edits = [
        CopiesEdit::Add(Box::default()),
        CopiesEdit::AddZone {
            place: MaskVector::ZERO,
            radius: 200.0,
        },
    ];
    let commands =
        edits.map(|edit| EditorAction::Command(EditorCommand::EditCopies { clip, edit }));
    scene.window.app().apply_actions(commands.into());
    scene.window.settle();
    let zone = scene.clip().copies().unwrap().zones().next().unwrap();
    let place = KeyframeParameter::Copies(ZoneKnob::Place.id(zone));
    let key = |at: f64| EditorCommand::SetClipKeyframe {
        clip,
        parameter: place,
        at: seconds(at),
        value: MaskVector::ZERO.into(),
    };
    for at in [1.0, 6.0] {
        let command = EditorAction::Command(key(at));
        scene.window.app().apply_actions(vec![command]);
    }
    scene.window.settle();
    let x = |scene: &Scene, at: f64| {
        let clip = scene.clip();
        let zones = clip
            .copies()
            .unwrap()
            .zones_at(clip.local_time(seconds(at)));
        zones[0].place.x
    };
    let middle = |scene: &Scene| {
        let label = "Zone 1 on the picture";
        scene.window.harness.get_by_label(label).rect().center()
    };
    scene.arm();
    let from = middle(&scene);
    let end = scene.glide(from, [Vec2::new(12.0, 0.0); 8]);
    assert!(scene.is_playing(), "показ начался сам");
    scene.button(end, false);
    scene.window.settle();
    assert!(scene.keys(place) >= 2);
    assert_eq!(scene.keys(POSITION), 0);
    let way = [1.0, 2.0, 2.8].map(|at| x(&scene, at));
    assert!(
        way[0] < way[1] && way[1] < way[2] && way[2] > 80.0,
        "{way:?}"
    );

    let last = scene.clip().end().as_secs_f64();
    scene.window.seek(last - 0.6);
    scene.arm();
    let from = middle(&scene);
    let end = scene.glide(from, [Vec2::new(0.0, 5.0); 8]);
    assert!(!scene.is_playing(), "клип кончился");
    assert!(scene.window.app().state.zones.grip().is_none());
    let done = scene.window.app().document().clone();
    let further = end + Vec2::new(0.0, 15.0);
    scene.window.harness.event(Event::PointerMoved(further));
    scene.window.harness.step();
    scene.button(further, false);
    scene.window.settle();
    assert_eq!(
        *scene.window.app().document(),
        done,
        "после дубля рука ничего не ведёт"
    );
}
