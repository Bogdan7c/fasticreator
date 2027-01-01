//! Вынесенные ручки графики так, как ими пользуется человек: поле имени у копии, точка и возврат, пункт
//! «Show outside» под правой кнопкой и список внутри графики.
use super::editing_tests::{Window, seconds};
use crate::{
    editor::{CompoundEdit, EditorCommand},
    model::{
        ids::{ClipId, CompoundId},
        keyframe::{KeyframeParameter, StyleParameter},
        project::{ClipSpec, LinkPolicy, SequenceId, TrackKind},
        shape::{Shape, ShapeKind},
        time::{Time, TimeRange},
    },
};
use egui::{Event, Key, Modifiers, Vec2, accesskit::Role};
use egui_kittest::kittest::{NodeT as _, Queryable as _};

const OPACITY: KeyframeParameter = KeyframeParameter::Style(StyleParameter::Opacity);

/// Плашка со звездой и титром «Name»; рядом лежит её копия.
struct Studio {
    window: Window,
    compound: CompoundId,
    star: ClipId,
    copies: [ClipId; 2],
}

impl Studio {
    fn new() -> Self {
        let mut window = Window::new();
        window.harness.set_size(Vec2::new(1700.0, 1300.0));
        let span = TimeRange::new(Time::ZERO, seconds(4.0)).unwrap();
        let specs = [
            ClipSpec::shape(Shape::new(ShapeKind::Star), span),
            ClipSpec::text("Title", "Name", span),
        ];
        for spec in specs {
            let command = EditorCommand::ConnectClip { spec };
            window.app().apply_command(command);
        }
        let clips: Vec<_> = {
            let clips = window.clips(TrackKind::Text);
            clips.iter().map(|clip| clip.id()).collect()
        };
        let star = *clips
            .iter()
            .find(|id| {
                let document = window.harness.state().document();
                document.clip(**id).unwrap().shape().is_some()
            })
            .unwrap();
        let fold = CompoundEdit::Fold {
            clips,
            links: LinkPolicy::PreserveLinks,
            center: None,
        };
        let command = EditorCommand::Compound(fold);
        window.app().apply_command(command);
        let first = window.clips(TrackKind::Text)[0].id();
        window.app().state.select_clip(first);
        window.settle();
        window.press(Modifiers::CTRL | Modifiers::COMMAND, Key::D);
        let copies: Vec<_> = {
            let clips = window.clips(TrackKind::Text);
            clips.iter().map(|clip| clip.id()).collect()
        };
        let [first, second] = copies[..] else {
            panic!("ожидали две копии: {copies:?}")
        };
        let clip = window.app().document().clip(first).unwrap();
        let compound = clip.compound().unwrap();
        let mut studio = Self {
            window,
            compound,
            star,
            copies: [first, second],
        };
        studio.select(0);
        studio
    }

    fn select(&mut self, copy: usize) {
        self.window.app().state.select_clip(self.copies[copy]);
        self.window.settle();
    }

    fn type_into(&mut self, label: &str, text: &str) {
        let harness = &self.window.harness;
        let field = harness.get_all_by_label(label);
        let is_field = |node: &egui_kittest::Node<'_>| {
            matches!(
                node.accesskit_node().role(),
                Role::TextInput | Role::MultilineTextInput
            )
        };
        // Так же подписано и имя самой графики, но оно выше вынесенного наружу.
        field
            .into_iter()
            .filter(is_field)
            .next_back()
            .unwrap()
            .click();
        self.window.settle();
        self.window
            .press(Modifiers::CTRL | Modifiers::COMMAND, Key::A);
        self.window
            .harness
            .input_mut()
            .events
            .push(Event::Text(text.to_owned()));
        self.window.settle();
    }

    /// Слова копии и слова, под которыми она видна на таймлайне.
    fn title(&self, copy: usize) -> String {
        let document = self.window.harness.state().document();
        document.clip(self.copies[copy]).unwrap().title().to_owned()
    }

    fn listed(&self) -> Vec<String> {
        let document = self.window.harness.state().document();
        let face = document.face_of(self.compound).iter();
        face.map(|knob| knob.name.clone()).collect()
    }

    fn sees(&self, label: &str) -> bool {
        let mut found = self.window.harness.query_all_by_label(label);
        found.next().is_some()
    }

    /// Правый щелчок по ромбику ручки и пункт меню.
    fn show_outside(&mut self, control: &str) {
        let diamond = format!("Add {control} keyframe at the playhead");
        self.window.harness.get_by_label(&diamond).click_secondary();
        self.window.settle();
        self.window.click("Show outside");
        self.window.settle();
    }

    fn enter(&mut self) {
        self.window.click("Open graphic");
        self.window.settle();
        let document = self.window.harness.state().document();
        assert_eq!(
            document.open_sequence(),
            SequenceId::Compound(self.compound)
        );
    }

    fn leave(&mut self, copy: usize) {
        let app = self.window.app();
        app.open_sequence(SequenceId::Root);
        self.window.settle();
        self.select(copy);
    }
}

/// Имя набирают у выделенной копии. Соседняя остаётся как была, а стрелка возвращает прежнее.
#[test]
fn a_name_is_typed_right_on_the_copy() {
    let mut studio = Studio::new();
    studio.type_into("Name", "Anna");
    assert_eq!(studio.title(0), "Anna");
    assert_eq!(studio.title(1), "Graphic 1");
    assert!(studio.sees("1 changed in this copy"));
    studio.window.click("Reset Name");
    assert!(!studio.sees("1 changed in this copy"));
    assert_eq!(studio.title(0), "Graphic 1");
    studio.window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(studio.title(0), "Anna");
    studio.window.click("Reset all");
    assert_eq!(studio.title(0), "Graphic 1");
}

/// Ручку выносят правой кнопкой внутри графики, а крутят и ставят на неё ключи уже у копии.
#[test]
fn a_control_is_shown_outside_and_keyed_on_the_copy() {
    let mut studio = Studio::new();
    studio.enter();
    let star = studio.star;
    studio.window.app().state.select_clip(star);
    studio.window.settle();
    studio.show_outside("Opacity");
    assert_eq!(studio.listed(), ["Name", "Opacity (Star)"]);
    studio.leave(0);
    let diamond = "Add Opacity (Star) keyframe at the playhead";
    studio.window.click(diamond);
    let document = studio.window.harness.state().document();
    let clip = document.clip(studio.copies[0]).unwrap();
    let knob = document.face_of(studio.compound)[1].id;
    assert!(clip.moves(KeyframeParameter::Outside(knob)));
    assert!(studio.sees("1 changed in this copy"));
    let other = document.clip(studio.copies[1]).unwrap();
    assert!(!other.moves(KeyframeParameter::Outside(knob)));
    // Внутри от этого ничего не изменилось.
    let inside = document.montage(SequenceId::Compound(studio.compound));
    let mut clips = inside.unwrap().clips();
    let star = clips.find(|clip| clip.id() == studio.star).unwrap();
    assert!(!star.moves(OPACITY));
}

/// Снаружи графики пункта нет: выносить ручку некуда.
#[test]
fn the_offer_is_made_only_inside_a_graphic() {
    let mut studio = Studio::new();
    let diamond = "Add Opacity keyframe at the playhead";
    studio
        .window
        .harness
        .get_by_label(diamond)
        .click_secondary();
    studio.window.settle();
    assert!(studio.sees("Follow another control\u{2026}"));
    assert!(!studio.sees("Show outside"));
}

/// Внутри графики, пока ничего не выделено, виден список: его переименовывают, убирают и возвращают.
#[test]
fn the_list_inside_names_hides_and_returns() {
    let mut studio = Studio::new();
    studio.enter();
    studio.window.app().state.clear_selection();
    studio.window.settle();
    assert!(studio.sees("Shown outside"));
    studio.type_into("Name of Name", "Who");
    studio.window.press(Modifiers::NONE, Key::Enter);
    studio.window.settle();
    assert_eq!(studio.listed(), ["Who"]);
    studio.window.click("Stop showing Who");
    assert!(studio.listed().is_empty());
    studio.window.click("Show Who");
    assert_eq!(studio.listed(), ["Who"]);
    studio.leave(0);
    studio.type_into("Who", "Anna");
    assert_eq!(studio.title(0), "Anna");
}
