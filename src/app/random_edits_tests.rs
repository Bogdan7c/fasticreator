//! Случайный монтаж мышью и клавишами: что бы человек ни делал, проект остаётся целым.
//!
//! Последовательность задаёт номер, поэтому найденная ошибка повторяется. Больше прогонов:
//! `FASTICUT_RANDOM_EDITS=200 cargo test random_edits`.

use super::editing_tests::Window;
use crate::editor::{EditorAction, EditorCommand};
use crate::model::creative::TransitionKind;
use crate::model::effects::BuiltInTransition;
use crate::model::project::{ClipEdge, Project, SourceEdit, Speed, Track, TrackKind, TrackState};
use crate::project_file::{AtomicProjectWriter, load_document, save_document};
use crate::state::timeline::TimelineTool;
use crate::test_support::TempDir;
use crate::ui::editor_request::{EditPoint, EditorActionRequest, RangeEdit};
use egui::{Modifiers, PointerButton, Pos2, Rect};
use egui_kittest::kittest::Queryable as _;

const DEFAULT_RUNS: u64 = 6;
const STEPS: usize = 45;

/// Простой повторяемый генератор: качества случайности тесту хватает, а зависимости нет.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) as usize) % sides
    }

    fn between(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * self.roll(1000) as f32 / 999.0
    }

    fn pick<T: Copy>(&mut self, items: &[T]) -> T {
        items[self.roll(items.len())]
    }
}

fn chips(window: &Window) -> Vec<Rect> {
    window
        .harness
        .get_all_by_label_contains("talk.mp4")
        .map(|node| node.rect())
        // Имя файла есть и в библиотеке, и в инспекторе: они в верхней половине окна.
        .filter(|rect| rect.top() > 440.0 && rect.width() > 2.0)
        .collect()
}

fn drag(window: &mut Window, from: Pos2, to: Pos2, modifiers: Modifiers) {
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers,
    };
    window
        .harness
        .event(egui::Event::ModifiersChanged(modifiers));
    window.harness.event(egui::Event::PointerMoved(from));
    window.harness.step();
    window.harness.event(button(from, true));
    window.harness.step();
    for part in 1..=4 {
        let at = from + (to - from) * (part as f32 / 4.0);
        window.harness.event(egui::Event::PointerMoved(at));
        window.harness.step();
    }
    window.harness.event(button(to, false));
    window
        .harness
        .event(egui::Event::ModifiersChanged(Modifiers::NONE));
    window.settle();
}

/// Делает один случайный шаг и называет его словами.
fn random_step(window: &mut Window, dice: &mut Dice) -> String {
    use EditorActionRequest as Action;
    let shown = chips(window);
    let action = if shown.is_empty() { 9 } else { dice.roll(14) };
    match action {
        // Тянем клип за тело или за край куда угодно.
        0..=4 => {
            let chip = dice.pick(&shown);
            let grip = match dice.roll(4) {
                0 => chip.left() + 2.0,
                1 => chip.right() - 2.0,
                _ => dice.between(chip.left() + 1.0, chip.right() - 1.0),
            };
            let from = Pos2::new(grip, chip.center().y);
            let to = from + egui::vec2(dice.between(-350.0, 350.0), dice.between(-110.0, 110.0));
            let modifiers = dice.pick(&[Modifiers::NONE, Modifiers::NONE, Modifiers::ALT]);
            drag(window, from, to, modifiers);
            format!("drag {from:?} -> {to:?} {modifiers:?}")
        }
        5 => {
            let at = dice.pick(&shown).center();
            let modifiers = dice.pick(&[Modifiers::NONE, Modifiers::CTRL]);
            window.click_at(at, PointerButton::Primary, modifiers);
            format!("click {at:?} {modifiers:?}")
        }
        6 | 7 => {
            let end = window.app().document().content_duration().as_secs_f64();
            let at = f64::from(dice.between(0.0, 1.0)) * end.max(0.1);
            window.seek(at);
            format!("seek {at:.3}")
        }
        8 => random_mode(window, dice),
        9 => {
            let edit = dice.pick(&[
                SourceEdit::Connect,
                SourceEdit::Insert,
                SourceEdit::Append,
                SourceEdit::Overwrite,
            ]);
            let media = window.app().document().media_sources()[0].id();
            window.app().place_source(media, edit);
            window.settle();
            format!("place {edit:?}")
        }
        _ => {
            let request = dice.pick(&[
                Action::SplitAtPlayhead,
                Action::SplitAtPlayhead,
                Action::SplitAllAtPlayhead,
                Action::TrimToPlayhead(ClipEdge::Start),
                Action::TrimToPlayhead(ClipEdge::End),
                Action::DeleteSelection,
                Action::RippleDeleteSelection,
                Action::DuplicateSelection,
                Action::CopySelection,
                Action::CutSelection,
                Action::PasteAtPlayhead,
                Action::PasteAttributes,
                Action::SelectAllClips,
                Action::SelectClipAtPlayhead,
                Action::ToggleClipsEnabled,
                Action::FreezeFrame,
                Action::ReverseSelection,
                Action::NudgeFrames(-1),
                Action::NudgeFrames(10),
                Action::AddMarker,
                Action::Range(RangeEdit::SetStart),
                Action::Range(RangeEdit::SetEnd),
                Action::Range(RangeEdit::AroundClip),
                Action::GoToEdit(EditPoint::Next),
                Action::GoToEdit(EditPoint::Previous),
                Action::Undo,
                Action::Redo,
            ]);
            let context = window.harness.ctx.clone();
            window.app().invoke_editor_action(request, &context);
            window.settle();
            format!("{request:?}")
        }
    }
}

/// Меняет режим монтажа, инструмент, замок дорожки или скорость клипа.
fn random_mode(window: &mut Window, dice: &mut Dice) -> String {
    match dice.roll(9) {
        0 => {
            window.app().state.timeline.toggle_main_magnet();
            "magnet".to_owned()
        }
        1 => {
            let tool = dice.pick(&[TimelineTool::Select, TimelineTool::Trim]);
            window.app().state.timeline.tool = tool;
            format!("tool {tool:?}")
        }
        2 => {
            window.app().state.timeline.toggle_snapping();
            "snapping".to_owned()
        }
        3 | 4 => {
            // Замок держится недолго: иначе большая часть шагов упиралась бы в него.
            let tracks = window.app().document().tracks();
            let locked = tracks.iter().find(|track| track.locked()).map(Track::id);
            let (track, lock) = match locked {
                Some(track) => (track, false),
                None if tracks.is_empty() => return "lock: no tracks".to_owned(),
                None => (tracks[dice.roll(tracks.len())].id(), true),
            };
            let state = TrackState::Lock(lock);
            let command = EditorCommand::SetTrackState { track, state };
            window
                .app()
                .apply_actions(vec![EditorAction::Command(command)]);
            window.settle();
            format!("lock {track:?} {lock}")
        }
        5 | 6 => {
            let dissolve = TransitionKind::BuiltIn(BuiltInTransition::CrossDissolve);
            window.app().add_transition_to_selection(dissolve);
            window.settle();
            "transition".to_owned()
        }
        _ => {
            let speed = Speed::from_multiplier(dice.pick(&[0.5, 1.0, 1.3, 2.0])).unwrap();
            let app = window.app();
            // Так же поступает инспектор: скорость получают все выделенные клипы.
            let parts =
                app.state
                    .selection()
                    .clips()
                    .iter()
                    .map(|clip| EditorCommand::SetClipSpeed {
                        clip: *clip,
                        speed,
                        gap: app.gap_policy(),
                        links: app.link_policy(),
                    });
            let command = EditorCommand::Group(parts.collect());
            app.apply_actions(vec![EditorAction::Command(command)]);
            window.settle();
            format!("speed {speed:?}")
        }
    }
}

/// Что не так с проектом, если что-то не так.
fn damage(document: &Project) -> Option<String> {
    let main = document.main_track().and_then(|id| document.track(id));
    for pair in main.iter().flat_map(|track| track.clips().windows(2)) {
        if pair[0].end() > pair[1].start() {
            return Some(format!(
                "клипы главной дорожки перекрылись: {:?} и {:?}",
                pair[0].timeline(),
                pair[1].timeline()
            ));
        }
    }
    for track in document.tracks() {
        for clip in track.clips() {
            if clip.start().is_negative() || clip.duration().ticks() <= 0 {
                return Some(format!("негодное место клипа: {:?}", clip.timeline()));
            }
            if clip.duration() < document.settings().frame_rate().frame_duration() {
                return Some(format!("клип короче кадра: {:?}", clip.timeline()));
            }
            if track.kind() != TrackKind::Video {
                continue;
            }
            for partner in document.linked_partners(clip.id()) {
                let sound = document.clip(partner).unwrap();
                if sound.timeline() != clip.timeline() {
                    return Some(format!(
                        "звук разошёлся с картинкой: {:?} и {:?}",
                        clip.timeline(),
                        sound.timeline()
                    ));
                }
            }
        }
    }
    None
}

fn play_run(seed: u64) {
    let mut window = Window::new();
    let original = window.app().document().clone();
    let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut story = Vec::new();
    for _ in 0..STEPS {
        story.push(random_step(&mut window, &mut dice));
        let app = window.app();
        let chosen = app.state.selection().clips();
        let half = chosen.iter().find(|clip| {
            let partners = app.document().linked_partners(**clip);
            partners.iter().any(|partner| !chosen.contains(partner))
        });
        if let Some(half) = half {
            panic!(
                "прогон {seed}: выделена половина пары {half:?}\n{}",
                story.join("\n")
            );
        }
        if let Some(problem) = damage(window.app().document()) {
            panic!("прогон {seed}: {problem}\n{}", story.join("\n"));
        }
    }
    let story = story.join("\n");

    // Файл хранит ровно то, что на экране.
    let folder = TempDir::new("random-edits");
    let path = folder.file("random.fcut");
    let finished = window.app().document().clone();
    save_document(&finished, &path, &AtomicProjectWriter).unwrap();
    let loaded = load_document(&path).unwrap_or_else(|error| {
        panic!("прогон {seed}: проект не открылся: {error:?}\n{story}");
    });
    // Сверяются файлы: затухание длиннее клипа хранится в памяти целиком, а в файл идёт
    // видимая часть.
    let again = folder.file("again.fcut");
    save_document(&loaded.document, &again, &AtomicProjectWriter).unwrap();
    let [saved, opened] = [&path, &again].map(|file| std::fs::read_to_string(file).unwrap());
    assert!(
        saved == opened,
        "прогон {seed}: файл отличается от проекта\n{story}"
    );

    // Отмена доводит до самого начала, повтор возвращает конец.
    while window.app().controller.can_undo() {
        window.app().controller.undo().unwrap();
    }
    assert_eq!(
        window.app().document().tracks(),
        original.tracks(),
        "прогон {seed}: отмена\n{story}"
    );
}

#[test]
fn random_edits_keep_the_project_whole() {
    let runs = std::env::var("FASTICUT_RANDOM_EDITS")
        .ok()
        .map_or(DEFAULT_RUNS, |runs| runs.parse().expect("число прогонов"));
    let workers = std::thread::available_parallelism().map_or(1, |count| count.get().min(6)) as u64;
    std::thread::scope(|scope| {
        for worker in 0..workers {
            scope.spawn(move || (worker..runs).step_by(workers as usize).for_each(play_run));
        }
    });
}
