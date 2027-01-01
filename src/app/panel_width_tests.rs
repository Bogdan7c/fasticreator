//! Ширину боковых панелей меняет только человек: содержимое обязано уместиться в отведённое, а не раздвигать панель.
//!
//! Проверяются самые длинные надписи левой панели и инспектора на обычной и на наименьшей ширине: ширина после та же, что
//! до, ничего не заезжает за край и одна надпись не налезает на другую.

use super::editing_tests::{Window, seconds};
use super::panel_chrome::{PanelMargins, surface_rect};
use super::sound_tests::add_sound;
use super::speech_edit_tests::click_word;
use super::transcript_tests::{BEST, say};
use crate::editor::EditorCommand;
use crate::library::{AudioShelf, EffectShelf, LibraryTab, WorldPiece};
use crate::model::chart::ChartKind;
use crate::model::media::{MediaSourceSpec, MediaStreams};
use crate::model::shape::ShapeKind;
use crate::model::simulation::ParticlePreset;
use crate::ui::left_library::LibraryAction;
use crate::workspace::PanelId;
use egui::{Modifiers, Pos2, Rect, Shape, Vec2};
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use model_store::Presence;

/// Окно человека из замечания: левая панель в нём 313 точек.
const FULL_SCREEN: Vec2 = Vec2::new(1920.0, 1080.0);
/// Такое же по ширине, но выше: весь инспектор виден без прокрутки, и проверяется каждый его ряд.
const TALL_SCREEN: Vec2 = Vec2::new(1920.0, 4000.0);
const USUAL_LIBRARY: f32 = 313.0;

fn outer(window: &Window, panel: PanelId) -> Rect {
    let state = egui::PanelState::load(&window.harness.ctx, panel.panel_id());
    state.expect("панель показана").outer_rect
}

fn surface(window: &mut Window, panel: PanelId) -> Rect {
    let chrome = window.app().config.layout.panel_chrome;
    let margins = PanelMargins::from_chrome(&chrome);
    let margin = match panel {
        PanelId::Library => margins.library,
        _ => margins.inspector,
    };
    surface_rect(outer(window, panel), margin)
}

/// Тянет край панели мышью, как человек. Панель сама остановится на своих пределах.
fn drag_edge(window: &mut Window, panel: PanelId, width: f32) {
    // Хватают за зазор рядом с поверхностью: сам край egui перекрыт соседом, нарисованным позже.
    let gutter = window.app().config.layout.panel_chrome.gutter_x / 2.0;
    let inside = surface(window, panel);
    // Новая ширина — это расстояние от неподвижного края до указателя.
    let place = outer(window, panel);
    let (from, to) = match panel {
        PanelId::Library => (inside.right() + gutter, place.left() + width),
        _ => (inside.left() - gutter, place.right() - width),
    };
    let height = inside.center().y;
    let (from, to) = (Pos2::new(from, height), Pos2::new(to, height));
    window.harness.hover_at(from);
    window.harness.step();
    window.harness.drag_at(from);
    window.harness.step();
    window.harness.hover_at(to);
    window.harness.step();
    window.harness.step();
    window.harness.drop_at(to);
    window.settle();
}

/// Надписи панели: где нарисованы и что в них.
fn texts(window: &mut Window, panel: PanelId) -> Vec<(Rect, Rect, String)> {
    let place = outer(window, panel).expand(1.0);
    let mut found = Vec::new();
    for clipped in &window.harness.output().shapes {
        if place.contains_rect(clipped.clip_rect) && clipped.clip_rect.is_positive() {
            collect(&clipped.shape, clipped.clip_rect, &mut found);
        }
    }
    found
}

fn collect(shape: &Shape, clip: Rect, found: &mut Vec<(Rect, Rect, String)>) {
    match shape {
        Shape::Text(text) => {
            let place = text.galley.rect.translate(text.pos.to_vec2());
            let is_seen = clip.intersect(place).height() > 1.0;
            if is_seen && !text.galley.text().trim().is_empty() {
                found.push((place, clip, text.galley.text().to_owned()));
            }
        }
        Shape::Vec(shapes) => shapes.iter().for_each(|it| collect(it, clip, found)),
        _ => {}
    }
}

/// Что в панели не поместилось.
fn faults(window: &mut Window, panel: PanelId, width: f32) -> Vec<String> {
    window.settle();
    window.settle();
    let mut faults = Vec::new();
    let now = outer(window, panel).width();
    if (now - width).abs() > 0.5 {
        faults.push(format!("ширина была {width}, стала {now}"));
    }
    let inside = surface(window, panel);
    // Строка вкладок библиотеки в узкой панели прокручивается вбок: так и задумано.
    let tabs_end = match panel {
        PanelId::Library => inside.top() + 62.0,
        _ => inside.top(),
    };
    let texts = texts(window, panel);
    eprintln!(
        "DBG {width} {now} {inside:?} {}: {:?}",
        texts.len(),
        texts
            .iter()
            .map(|(p, _, t)| format!("{t} {:.0}-{:.0}@{:.0}", p.left(), p.right(), p.top()))
            .collect::<Vec<_>>()
    );
    for (place, _, text) in &texts {
        if place.right() > inside.right() + 0.5 && place.top() >= tabs_end {
            let over = place.right() - inside.right();
            faults.push(format!("за краем на {over:.0}: «{text}»"));
        }
    }
    for (index, (place, clip, text)) in texts.iter().enumerate() {
        for (other, other_clip, second) in &texts[index + 1..] {
            let common = place
                .intersect(*clip)
                .intersect(other.intersect(*other_clip));
            if common.width() > 1.5 && common.height() > 1.5 && place.top() >= tabs_end {
                faults.push(format!("налезают: «{text}» и «{second}»"));
            }
        }
    }
    faults
}

/// Что показать перед замером и как это зовут в отчёте.
type Scene = (&'static str, fn(&mut Window));

fn library_scenes() -> Vec<Scene> {
    fn tab(window: &mut Window, tab: LibraryTab) {
        window.app().state.library.select_tab(tab);
        window.settle();
    }
    fn effects(window: &mut Window, shelf: EffectShelf) {
        tab(window, LibraryTab::Effects);
        window.app().state.library.effect_shelf = shelf;
    }
    fn audio(window: &mut Window, shelf: AudioShelf) {
        tab(window, LibraryTab::Audio);
        window.app().state.library.audio_shelf = shelf;
    }
    vec![
        ("Media", |window| tab(window, LibraryTab::Media)),
        ("Media: длинное имя", |window| {
            let path = "/tmp/Interview_with_the_extraordinarily_long_named_guest_final_v2.mp4";
            let streams = MediaStreams {
                video: true,
                audio: true,
            };
            let name = "Interview with the extraordinarily long named guest (final) v2.mp4";
            let spec = MediaSourceSpec::new(name, streams, seconds(20.0)).with_path(path);
            let add = EditorCommand::AddMediaSource { spec };
            window.app().controller.apply(add).unwrap();
        }),
        ("Media: ничего не найдено", |window| {
            window.app().state.library.query.search = "nothing like this".into();
        }),
        ("Audio: файлы", |window| {
            window.app().state.library.query.search.clear();
            audio(window, AudioShelf::Files);
        }),
        ("Audio: инструменты", |window| {
            audio(window, AudioShelf::Instruments)
        }),
        ("Audio: эффекты", |window| {
            audio(window, AudioShelf::Effects)
        }),
        ("Text", |window| tab(window, LibraryTab::Text)),
        ("Graphics", |window| tab(window, LibraryTab::Graphics)),
        ("Effects: все", |window| {
            effects(window, EffectShelf::All)
        }),
        ("Effects: видео", |window| {
            effects(window, EffectShelf::Picture)
        }),
        ("Effects: переходы", |window| {
            effects(window, EffectShelf::Transitions)
        }),
        ("Effects: звук", |window| {
            effects(window, EffectShelf::Sound)
        }),
        ("Color", |window| tab(window, LibraryTab::Color)),
    ]
}

/// Вкладка субтитров по шагам: приглашение, ход работы, паузы, выделенные слова.
fn check_captions(width: f32, report: &mut Vec<String>) {
    let (mut window, speech, _) = captions_window(width, Presence::Ready);
    let mut look = |window: &mut Window, scene: &str| {
        let found = faults(window, PanelId::Library, width);
        report.extend(found.into_iter().map(|fault| format!("{scene}: {fault}")));
    };
    look(&mut window, "Captions: приглашение");
    window.click("Transcribe");
    speech.state().progress = Some(media_engine::transcript::SpeechProgress::Working(0.42));
    look(&mut window, "Captions: слушает");
    say(
        &speech,
        &[
            ("Supercalifragilisticexpialidocious, absolutely", 1.0),
            ("три пять", 5.0),
        ],
    );
    speech.state().progress = Some(media_engine::transcript::SpeechProgress::Ready);
    window.wait_until("всё расслышано", |window| {
        let app = window.app();
        app.transcript.has_heard(&app.controller)
    });
    add_sound(&mut window, "/media/song.mp3");
    window.wait_until("всё расслышано", |window| {
        let app = window.app();
        app.transcript.has_heard(&app.controller)
    });
    look(&mut window, "Captions: текст");
    window.click("Pauses");
    look(&mut window, "Captions: паузы, есть что укоротить");
    window.click("Listen");
    look(&mut window, "Captions: паузы, слушают");
    window.click("Pause 2.0 s");
    look(&mut window, "Captions: паузы, укорачивать нечего");
    window.click("Done");
    click_word(&mut window, "три пять", "три", Modifiers::NONE);
    look(&mut window, "Captions: выделенное слово");
}

/// Модели ещё нет: самые длинные кнопки и строка загрузки.
fn check_download(width: f32, report: &mut Vec<String>) {
    let (mut window, _, models) = captions_window(width, Presence::Absent);
    let mut look = |window: &mut Window, scene: &str| {
        let found = faults(window, PanelId::Library, width);
        report.extend(found.into_iter().map(|fault| format!("{scene}: {fault}")));
    };
    look(&mut window, "Captions: модели нет");
    window.click("Download and transcribe");
    models.bring(BEST, 1_200_000_000);
    window.wait_until("видно, сколько скачано", |window| {
        let mut found = window.harness.query_all_by_label_contains("1.2 GB");
        found.next().is_some()
    });
    look(&mut window, "Captions: модель качается");
}

fn captions_window(
    width: f32,
    presence: Presence,
) -> (
    Window,
    crate::engine::speech::fake::FakeSpeech,
    crate::engine::models::fake::FakeModels,
) {
    let (mut window, speech, models) = super::transcript_tests::window(presence);
    window.harness.set_size(FULL_SCREEN);
    window.settle();
    drag_edge(&mut window, PanelId::Library, width);
    (window, speech, models)
}

/// Наименьшая ширина панели: куда она встаёт, если тянуть край до упора.
fn narrowest(panel: PanelId) -> f32 {
    let mut window = Window::new();
    window.harness.set_size(FULL_SCREEN);
    window.settle();
    drag_edge(&mut window, panel, 1.0);
    outer(&window, panel).width()
}

#[test]
fn the_library_keeps_the_width_a_person_gave_it() {
    let mut report = Vec::new();
    for width in [USUAL_LIBRARY, narrowest(PanelId::Library)] {
        let mut window = Window::new();
        window.harness.set_size(FULL_SCREEN);
        window.settle();
        drag_edge(&mut window, PanelId::Library, width);
        let width = outer(&window, PanelId::Library).width();
        let mut found = Vec::new();
        for (name, show) in library_scenes() {
            show(&mut window);
            let faults = faults(&mut window, PanelId::Library, width);
            found.extend(faults.into_iter().map(|fault| format!("{name}: {fault}")));
        }
        check_captions(width, &mut found);
        check_download(width, &mut found);
        report.extend(found.into_iter().map(|line| format!("[{width:.0}] {line}")));
    }
    assert!(report.is_empty(), "{report:#?}");
}

/// Всё, что кладут на монтаж из библиотеки: у каждого свой инспектор.
fn every_kind() -> Vec<LibraryAction> {
    let shapes = [
        ShapeKind::Rectangle,
        ShapeKind::Ellipse,
        ShapeKind::Polygon,
        ShapeKind::Star,
        ShapeKind::Line,
        ShapeKind::Arrow,
        ShapeKind::Callout,
    ];
    let pieces = [WorldPiece::Ground, WorldPiece::Wall];
    let mut kinds = vec![LibraryAction::CreateTitle, LibraryAction::CreateCounter];
    kinds.extend(shapes.map(LibraryAction::CreateShape));
    let particles = ParticlePreset::all().iter();
    kinds.extend(particles.map(|preset| LibraryAction::CreateParticles(preset.id())));
    kinds.extend(pieces.map(LibraryAction::CreateWorldPiece));
    kinds.push(LibraryAction::CreateChart {
        kind: ChartKind::Bars,
        table: None,
    });
    kinds
}

/// Все вкладки инспектора, какие есть у выбранного.
fn check_inspector(window: &mut Window, scene: &str, width: f32, report: &mut Vec<String>) {
    let mut look = |window: &mut Window, place: &str| {
        let found = faults(window, PanelId::Inspector, width);
        report.extend(found.into_iter().map(|fault| format!("{place}: {fault}")));
    };
    look(window, scene);
    for tab in ["Video", "Color", "Audio", "Info"] {
        let role = egui::accesskit::Role::Button;
        let inside = surface(window, PanelId::Inspector);
        let is_offered = window
            .harness
            .query_all_by_label(tab)
            .filter(|node| node.accesskit_node().role() == role)
            .any(|node| node.rect().left() >= inside.left());
        if is_offered {
            window.open_inspector_tab(tab);
            look(window, &format!("{scene}, {tab}"));
        }
    }
}

#[test]
fn the_inspector_keeps_the_width_a_person_gave_it() {
    let mut report = Vec::new();
    for width in [USUAL_LIBRARY, narrowest(PanelId::Inspector)] {
        let mut window = Window::new();
        window.harness.set_size(TALL_SCREEN);
        window.settle();
        drag_edge(&mut window, PanelId::Inspector, width);
        let width = outer(&window, PanelId::Inspector).width();
        let mut found = Vec::new();
        check_inspector(&mut window, "Проект", width, &mut found);
        let clip = window.video(0);
        window.app().state.select_clip(clip);
        check_inspector(&mut window, "Видео", width, &mut found);
        add_sound(&mut window, "/media/song.mp3");
        let document = window.app().controller.known();
        let sound = document.tracks().last().unwrap().clips()[0].id();
        window.app().state.select_clip(sound);
        check_inspector(&mut window, "Звук", width, &mut found);
        for kind in every_kind() {
            let name = format!("{kind:?}");
            window.app().apply_library_actions(vec![kind]);
            window.settle();
            check_inspector(&mut window, &name, width, &mut found);
        }
        report.extend(found.into_iter().map(|line| format!("[{width:.0}] {line}")));
    }
    report.sort();
    report.dedup();
    assert!(report.is_empty(), "{report:#?}");
}
