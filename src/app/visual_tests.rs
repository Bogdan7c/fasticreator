//! Raster-регрессии настоящего compose и interaction изменённых controls.
//! Golden-файлы — принятый вид самого Fasticreator.

mod compounds;
mod grading;
mod sound;
mod speed;
mod transcript;
mod voice;
mod works;

use super::EditorApp;
use crate::config::AppConfig;
use crate::model::fixtures::{Fixture, FixtureId};
use crate::model::ids::ClipId;
use crate::workspace::{SettingsHome, UiScale, Workspace};
use egui::{Event, PointerButton, Pos2, Vec2};
use egui_kittest::{
    Harness, SnapshotOptions,
    kittest::{NodeT as _, Queryable},
};
use std::path::{Path, PathBuf};

const SIZES: [(u32, u32); 4] = [(1360, 780), (1366, 768), (1200, 640), (1920, 1080)];
const SCALES: [(u32, UiScale); 3] = [
    (100, UiScale::Percent100),
    (125, UiScale::Percent125),
    (150, UiScale::Percent150),
];
const GOLDENS: &str = "docs/visual-parity/goldens";

#[derive(Clone, Copy)]
enum Evidence {
    Compare,
    // Отдельный ручной генератор пишет только кандидаты /tmp, никогда принятые goldens.
    CaptureCandidates,
}

fn harness(fixture: FixtureId, size: Vec2, scale: UiScale) -> Harness<'static, EditorApp> {
    let percent = (scale.factor() * 100.0) as u32;
    harness_with(
        fixture,
        size,
        &format!("version = 1\nscale = \"{percent}\"\n"),
    )
}

/// Окно с готовыми настройками рабочего места, как после запуска с этим файлом.
fn harness_with(fixture: FixtureId, size: Vec2, settings: &str) -> Harness<'static, EditorApp> {
    let mut app = EditorApp::for_tests_with_fixture(AppConfig::default(), Fixture::load(fixture));
    // Загружаем начальную workspace конфигурацию, как native CLI. SetScale во время
    // setup создал бы dirty layout и ложную ошибку сохранения в long-running gallery.
    let directory = crate::test_support::TempDir::new("visual-workspace");
    let path = directory.path().join("workspace.toml");
    std::fs::write(&path, settings).unwrap();
    app.workspace = Workspace::new(SettingsHome::at(path));
    let mut harness = Harness::builder()
        .renderer(crate::painter::snapshots::renderer())
        .with_size(size)
        // Это системная плотность. UI zoom задаётся workspace config, как в настоящем окне.
        .with_pixels_per_point(1.0)
        .with_step_dt(1.0 / 60.0)
        // Общий root восстанавливает viewport bounds поверх 8-point margin harness.
        .build_ui_state(|ui, app| app.compose(ui), app);
    // Шрифты те же, что в настоящем окне.
    crate::theme::fonts::install(&harness.ctx);
    settle(&mut harness);
    harness
}

fn settle(harness: &mut Harness<'_, EditorApp>) {
    // Фиксированное время позволяет mock thumbnails и preview дойти до presentation.
    for _ in 0..15 {
        harness.step();
    }
    // Волны слушает служба в своём потоке, и часы окна ей не указ.
    harness.state().waits_for_waves();
    harness.step();
    // И файлы читает она же.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !harness.state().asked_works.is_empty() {
        assert!(std::time::Instant::now() < deadline, "просьба не кончилась");
        harness.step();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

/// Какой на картинке должна быть полоса работ внизу окна.
#[derive(Clone, Copy, PartialEq, Eq)]
enum WorksStrip {
    Shown,
    Hidden,
}

/// Картинка окна, где ничего не ждут: полосы работ на ней нет.
fn evidence(harness: &mut Harness<'_, EditorApp>, name: &str, mode: Evidence) {
    wait_for_strip(harness, name, WorksStrip::Hidden);
    capture(harness, name, mode);
}

/// Картинка окна, где идёт работа: полоса о ней уже показана.
fn evidence_at_work(harness: &mut Harness<'_, EditorApp>, name: &str, mode: Evidence) {
    // Срок полосы выжидают без кадров, а потом рисуют всегда поровну: число кадров не должно зависеть от скорости машины,
    // иначе мигающая чёрточка набора выходит на снимке то видна, то нет.
    std::thread::sleep(harness.state().config.layout.works.appears_after);
    settle(harness);
    wait_for_strip(harness, name, WorksStrip::Shown);
    capture(harness, name, mode);
}

/// Полоса показывает работу не сразу, а спустя `layout.works.appears_after` по настоящим часам. Без ожидания одна и та же
/// картинка выходит то с полосой, то без неё.
fn wait_for_strip(harness: &mut Harness<'_, EditorApp>, name: &str, wanted: WorksStrip) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        let app = harness.state();
        let appears_after = app.config.layout.works.appears_after;
        let works = &app.state.works;
        let is_ready = match wanted {
            WorksStrip::Hidden => works.is_empty(),
            WorksStrip::Shown => {
                !works.is_empty() && works.iter().all(|work| work.age >= appears_after)
            }
        };
        if is_ready {
            return;
        }
        let expected = match wanted {
            WorksStrip::Hidden => "работ быть не должно",
            WorksStrip::Shown => "полоса работ должна быть видна",
        };
        assert!(
            std::time::Instant::now() < deadline,
            "{name}: {expected}, а работы такие: {works:?}"
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
        settle(harness);
    }
}

fn capture(harness: &mut Harness<'_, EditorApp>, name: &str, mode: Evidence) {
    match mode {
        Evidence::CaptureCandidates => {
            let directory = Path::new("/tmp/fasticreator-golden-candidates");
            std::fs::create_dir_all(directory).unwrap();
            let image = harness
                .render()
                .expect("raster renderer must render actual compose");
            image.save(directory.join(format!("{name}.png"))).unwrap();
        }
        Evidence::Compare => {
            assert!(
                std::env::var_os("UPDATE_SNAPSHOTS").is_none(),
                "Do not update accepted goldens from a test run; render candidates and review them first"
            );
            assert!(
                Path::new(GOLDENS).join(format!("{name}.png")).is_file(),
                "Missing accepted Fasticreator golden: {name}"
            );
            harness
                .try_snapshot_options(
                    name,
                    &SnapshotOptions::new()
                        .output_path(GOLDENS)
                        .threshold(0.6)
                        .max_failed_pixels(0),
                )
                .unwrap();
        }
    }
}

fn size_matrix(mode: Evidence) {
    for (fixture, label) in [
        (FixtureId::EmptyProject, "empty"),
        (FixtureId::Demo, "demo"),
    ] {
        for (width, height) in SIZES {
            for (percent, scale) in SCALES {
                let mut ui = harness(fixture, Vec2::new(width as f32, height as f32), scale);
                let name = format!("{label}-{width}x{height}-{percent}");
                evidence(&mut ui, &name, mode);
            }
        }
    }
}

fn selected_video(ui: &mut Harness<'_, EditorApp>) -> crate::model::ids::ClipId {
    let clip = ui
        .state()
        .document()
        .tracks()
        .iter()
        .flat_map(|track| track.clips())
        .find(|clip| clip.stream() == crate::model::media::MediaKind::Video)
        .unwrap()
        .id();
    ui.state_mut().state.select_clip(clip);
    settle(ui);
    clip
}

/// Масштаб с плавным ходом и ручка эффекта с ровным: обе дорожки видны в раскрытой области.
fn animate(ui: &mut Harness<'_, EditorApp>, clip: ClipId) {
    use crate::editor::EditorCommand;
    use crate::model::creative::EffectKind;
    use crate::model::effects::BuiltInEffect;
    use crate::model::keyframe::{EasingPreset, KeyframeParameter, StyleParameter};
    use crate::model::time::Time;
    use crate::test_support::knob;
    let blur = EffectKind::from(BuiltInEffect::GaussianBlur);
    ui.state_mut().add_effect_to_selection(blur);
    let document = ui.state().document();
    let clip_now = document.clip(clip).unwrap();
    let effect = clip_now.effects().instances()[0].id();
    let end = clip_now.duration();
    let knob = KeyframeParameter::Effect {
        effect,
        key: knob("radius"),
    };
    let mut commands = Vec::new();
    for (parameter, from, to) in [
        // Масштаб измеряется в процентах, не в множителях.
        (StyleParameter::Scale.into(), 100.0, 140.0),
        (knob, 80.0, 0.0),
    ] {
        for (at, value) in [(Time::ZERO, from), (end, to)] {
            commands.push(EditorCommand::SetClipKeyframe {
                clip,
                parameter,
                at,
                value: value.into(),
            });
        }
    }
    commands.push(EditorCommand::SetClipKeyframeEasing {
        clip,
        parameter: StyleParameter::Scale.into(),
        at: Time::ZERO,
        easing: EasingPreset::SmoothBoth.easing(),
    });
    for command in commands {
        ui.state_mut().controller.apply(command).unwrap();
    }
}

/// Маски: простая фигура с мягким краем и контур с плавной точкой; список режимов наложения.
fn mask_gallery(mode: Evidence) {
    use crate::editor::EditorCommand;
    use crate::model::mask::{
        Contour, ContourPoint, MaskOwner, MaskParameter, MaskShape, MaskTemplate, MaskVector,
    };
    use crate::model::project::MaskEdit;
    let mut ui = harness(
        FixtureId::Demo,
        Vec2::new(1360.0, 1100.0),
        UiScale::Percent100,
    );
    let clip = selected_video(&mut ui);
    let mut soft = MaskTemplate::centered(MaskShape::Rectangle, (1920.0, 1080.0));
    soft.values = soft
        .values
        .with(MaskParameter::Feather, 160.0)
        .with(MaskParameter::Roundness, 40.0)
        .with(MaskParameter::Rotation, -12.0);
    let point = |x, y, bend: f32| ContourPoint {
        position: MaskVector::new(x, y),
        handle_in: MaskVector::new(-bend, 0.0),
        handle_out: MaskVector::new(bend, 0.0),
    };
    let points = vec![
        point(0.0, -300.0, 180.0),
        point(420.0, 60.0, 0.0),
        point(-60.0, 320.0, 0.0),
        point(-380.0, 0.0, 0.0),
    ];
    let contour = MaskTemplate::drawn(&Contour::new(points).unwrap());
    for (template, name) in [(soft, "mask-shape"), (contour, "mask-contour")] {
        let owner = MaskOwner::Clip;
        let edit = MaskEdit::Add { owner, template };
        let command = EditorCommand::EditClipMask { clip, edit };
        ui.state_mut()
            .apply_actions(vec![crate::editor::EditorAction::Command(command)]);
        settle(&mut ui);
        evidence(&mut ui, name, mode);
    }
    ui.state_mut().state.mask_tool.close();
    ui.get_all_by_role(egui::accesskit::Role::ComboBox)
        .find(|list| list.accesskit_node().value().as_deref() == Some("Normal"))
        .expect("нет списка режимов наложения")
        .click();
    ui.remove_cursor();
    settle(&mut ui);
    evidence(&mut ui, "blend-list", mode);
}

fn state_gallery(mode: Evidence) {
    mask_gallery(mode);
    grading::gallery(mode);
    grading::tools(mode);
    grading::folders(mode);
    grading::shared(mode);
    grading::color_mask(mode);
    compounds::gallery(mode);
    speed::gallery(mode);
    sound::gallery(mode);
    voice::gallery(mode);
    transcript::gallery(mode);
    use crate::library::{EffectShelf, LibraryTab};
    use crate::model::shape::{ShapeEdit, ShapeKnob};
    let mut ui = harness(
        FixtureId::Demo,
        Vec2::new(1360.0, 780.0),
        UiScale::Percent100,
    );
    let video = selected_video(&mut ui);
    evidence(&mut ui, "selected-video", mode);
    animate(&mut ui, video);
    ui.state_mut().state.toggle_key_panel();
    settle(&mut ui);
    evidence(&mut ui, "keyframes", mode);
    // Меню плавности открывает щелчок по ходу между ключами.
    ui.get_by_label("Easing: Scale from 0.00 s").click();
    ui.remove_cursor();
    settle(&mut ui);
    evidence(&mut ui, "easing-menu", mode);
    // Эффект со всеми видами ручек; высокое окно показывает их без прокрутки.
    let mut ui = harness(
        FixtureId::Demo,
        Vec2::new(1360.0, 1240.0),
        UiScale::Percent100,
    );
    selected_video(&mut ui);
    let blades = property::KnobValue::Choice(crate::test_support::knob("blades"));
    let flare = crate::test_support::sample_effect();
    let flare = flare.with_value(crate::test_support::knob("shape"), &blades);
    ui.state_mut()
        .add_effect_to_selection(flare.expect("образец знает такую форму"));
    settle(&mut ui);
    ui.state_mut().wait_for_effect_trials();
    ui.remove_cursor();
    settle(&mut ui);
    evidence(&mut ui, "effect-knobs", mode);
    grading::shapes(mode);
    // Каждое editing-состояние имеет отдельный document/context: соседний snapshot
    // не наследует открытые lanes, selection, hover или историю предыдущего сценария.
    let mut ui = harness(
        FixtureId::EmptyProject,
        Vec2::new(1360.0, 780.0),
        UiScale::Percent100,
    );
    ui.state_mut().state.library.select_tab(LibraryTab::Text);
    settle(&mut ui);
    ui.get_by_label("Title").click();
    ui.remove_cursor();
    settle(&mut ui);
    assert!(
        ui.state()
            .state
            .selection()
            .primary()
            .and_then(|id| ui.state().document().clip(id))
            .unwrap()
            .text_presentation()
            .is_some()
    );
    evidence(&mut ui, "text", mode);

    let mut ui = harness(
        FixtureId::EmptyProject,
        Vec2::new(1360.0, 1100.0),
        UiScale::Percent100,
    );
    ui.state_mut()
        .state
        .library
        .select_tab(LibraryTab::Graphics);
    settle(&mut ui);
    ui.get_by_label("Callout").click();
    ui.remove_cursor();
    settle(&mut ui);
    let callout = ui.state().state.selection().primary().unwrap();
    let outline = crate::editor::EditorCommand::EditClipShape {
        clip: callout,
        edit: ShapeEdit::Values(
            [(ShapeKnob::Outline.id(), property::KnobValue::Flag(true))].into(),
        ),
    };
    let outline = crate::editor::EditorAction::Command(outline);
    ui.state_mut().apply_actions(vec![outline]);
    settle(&mut ui);
    evidence(&mut ui, "graphics", mode);

    let mut ui = harness(
        FixtureId::Demo,
        Vec2::new(1360.0, 780.0),
        UiScale::Percent100,
    );
    let video = selected_video(&mut ui);
    ui.state_mut().state.library.select_tab(LibraryTab::Effects);
    settle(&mut ui);
    ui.get_by_label("Vignette").click();
    ui.remove_cursor();
    settle(&mut ui);
    assert!(
        !ui.state()
            .document()
            .clip(video)
            .unwrap()
            .effects()
            .instances()
            .is_empty()
    );
    evidence(&mut ui, "effects", mode);

    let mut ui = harness(
        FixtureId::Demo,
        Vec2::new(1360.0, 780.0),
        UiScale::Percent100,
    );
    let video = selected_video(&mut ui);
    ui.state_mut()
        .controller
        .apply(crate::editor::EditorCommand::SplitClips {
            clips: vec![video],
            at: crate::model::time::Time::from_ticks(crate::model::time::TICKS_PER_SECOND),
            links: crate::model::project::LinkPolicy::IgnoreLinks,
        })
        .unwrap();
    let clips: Vec<_> = ui
        .state()
        .document()
        .tracks()
        .iter()
        .flat_map(|track| track.clips())
        .filter(|clip| clip.stream() == crate::model::media::MediaKind::Video)
        .take(2)
        .map(|clip| clip.id())
        .collect();
    ui.state_mut().state.set_selection(&clips, false);
    ui.state_mut().state.library.select_tab(LibraryTab::Effects);
    ui.state_mut().state.library.effect_shelf = EffectShelf::Transitions;
    settle(&mut ui);
    ui.get_by_label("Circle open").click();
    ui.remove_cursor();
    settle(&mut ui);
    assert_eq!(ui.state().document().transitions().len(), 1);
    evidence(&mut ui, "transitions", mode);

    let mut ui = harness(
        FixtureId::Demo,
        Vec2::new(1360.0, 780.0),
        UiScale::Percent100,
    );
    // Настоящий верхний control, modal route и production unavailable остаются проверяемыми.
    ui.get_by_label("Export").click();
    settle(&mut ui);
    // Домашняя папка у каждой машины своя.
    ui.state_mut()
        .export_ui
        .set_output(std::path::Path::new("/videos/Untitled.mp4"));
    ui.remove_cursor();
    settle(&mut ui);
    evidence(&mut ui, "export-dialog", mode);

    // Ход экспорта и вопрос при закрытии. Кодирует управляемый исполнитель.
    let folder = crate::test_support::TempDir::new("export-gallery");
    ui.state_mut().gets_ready_to_export();
    ui.state_mut()
        .export_ui
        .set_output(&folder.path().join("Untitled.mp4"));
    settle(&mut ui);
    ui.get_by_label("Export video").click();
    settle(&mut ui);
    ui.state()
        .fake_exports
        .send(crate::export::RunEvent::Progress(0.42));
    ui.state().waits_for_exports();
    settle(&mut ui);
    ui.state_mut()
        .export_ui
        .set_output(std::path::Path::new("/videos/Untitled.mp4"));
    ui.remove_cursor();
    settle(&mut ui);
    evidence(&mut ui, "export-running", mode);
    ui.state_mut().request_close();
    settle(&mut ui);
    evidence(&mut ui, "export-close-question", mode);
}

/// Светлая тема: те же экраны, где лежит больше всего разных поверхностей.
fn light_gallery(mode: Evidence) {
    use crate::library::LibraryTab;
    const LIGHT: &str = "version = 2\ntheme = \"light\"\n";
    let size = Vec2::new(1360.0, 780.0);
    let mut ui = harness_with(FixtureId::EmptyProject, size, LIGHT);
    evidence(&mut ui, "light-empty", mode);

    let mut ui = harness_with(FixtureId::Demo, size, LIGHT);
    selected_video(&mut ui);
    evidence(&mut ui, "light-selected-video", mode);
    ui.state_mut().state.library.select_tab(LibraryTab::Effects);
    ui.state_mut().state.toggle_key_panel();
    settle(&mut ui);
    evidence(&mut ui, "light-effects-keyframes", mode);

    ui.get_by_label("Export").click();
    settle(&mut ui);
    ui.state_mut()
        .export_ui
        .set_output(std::path::Path::new("/videos/Untitled.mp4"));
    ui.remove_cursor();
    settle(&mut ui);
    evidence(&mut ui, "light-export-dialog", mode);
}

#[test]
fn light_theme_raster_regressions() {
    light_gallery(Evidence::Compare);
}

#[test]
fn fixed_size_and_zoom_raster_regressions() {
    size_matrix(Evidence::Compare);
}

#[test]
fn editing_states_raster_regressions() {
    state_gallery(Evidence::Compare);
}

#[test]
fn awaited_works_raster_regressions() {
    works::gallery(Evidence::Compare);
}

#[test]
#[ignore = "Explicit candidate generator; inspect images before copying any accepted golden"]
fn capture_visual_candidates() {
    size_matrix(Evidence::CaptureCandidates);
    state_gallery(Evidence::CaptureCandidates);
    interaction_gallery(Evidence::CaptureCandidates);
    light_gallery(Evidence::CaptureCandidates);
    works::gallery(Evidence::CaptureCandidates);
}

struct ImportPicker;
impl super::picker::FilePicker for ImportPicker {
    fn pick_project_to_open(&self) -> Option<PathBuf> {
        None
    }
    fn pick_project_to_save(&self, _: &std::path::Path) -> Option<PathBuf> {
        None
    }
    fn pick_video_to_save(&self, _: &std::path::Path) -> Option<std::path::PathBuf> {
        None
    }
    fn pick_subtitles_to_save(&self, _: &std::path::Path) -> Option<std::path::PathBuf> {
        None
    }
    fn pick_font_file(&self) -> Option<std::path::PathBuf> {
        None
    }
    fn pick_lut_file(&self) -> Option<std::path::PathBuf> {
        None
    }

    fn pick_media_files(&self) -> Vec<PathBuf> {
        vec![PathBuf::from("/media/visual-import.mp4")]
    }
}

#[test]
fn empty_primary_import_reaches_document_and_rendered_thumbnail() {
    use super::tests::{collect_text, text_centers};
    let mut ui = harness(
        FixtureId::EmptyProject,
        Vec2::new(1360.0, 780.0),
        UiScale::Percent100,
    );
    ui.state_mut().attach_save_flow(
        Box::new(crate::project_file::AtomicProjectWriter),
        Box::new(ImportPicker),
    );
    let position = text_centers(&ui.output().shapes, "Import")
        .into_iter()
        .max_by(|a, b| a.x.total_cmp(&b.x))
        .unwrap();
    // Настоящие pointer press/release; sidebar Import имеет другую семантику и не выбирается.
    ui.input_mut().events.extend([
        Event::PointerMoved(position),
        Event::PointerButton {
            pos: position,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        },
    ]);
    ui.step();
    ui.input_mut().events.push(Event::PointerButton {
        pos: position,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Default::default(),
    });
    ui.step();
    ui.input_mut().events.push(Event::PointerMoved(Pos2::ZERO));
    settle(&mut ui);
    assert_eq!(ui.state().document().media_sources().len(), 1);
    let mut labels = Vec::new();
    for shape in &ui.output().shapes {
        collect_text(&shape.shape, &mut labels);
    }
    assert!(
        labels.iter().any(|label| label == "visual-import.mp4"),
        "import must become a painted card"
    );
    assert!(ui.output().shapes.iter().any(|shape| matches!(&shape.shape, egui::Shape::Mesh(mesh) if mesh.texture_id != egui::TextureId::default())), "import must reach thumbnail presentation");
}

#[test]
fn every_tab_shows_its_whole_catalogue() {
    for tab in crate::library::LibraryTab::ALL {
        let mut ui = harness(
            FixtureId::Demo,
            Vec2::new(1920.0, 1080.0),
            UiScale::Percent100,
        );
        ui.get_by_label(tab.label()).click();
        settle(&mut ui);
        assert_eq!(ui.state().state.library.tab, tab);
        let (styles, effects, favorites) = Default::default();
        let shelves = crate::library::Shelves {
            drawings: &[],
            templates: &[],
            styles: &styles,
            effects: &effects,
            favorites: &favorites,
            shelf: Default::default(),
            audio: Default::default(),
        };
        for group in crate::library::catalog(tab, shelves) {
            for entry in group.entries {
                ui.get_by_label(entry.label(shelves));
            }
        }
    }
}

/// Ряд служб ушёл: ввозить файлы некому.
fn disable_analysis(ui: &mut Harness<'_, EditorApp>) {
    ui.state_mut().engine_ports.close();
    settle(ui);
}

fn interaction_gallery(mode: Evidence) {
    let mut ui = harness(
        FixtureId::EmptyProject,
        Vec2::new(1360.0, 780.0),
        UiScale::Percent100,
    );
    let position = super::tests::text_centers(&ui.output().shapes, "Import")
        .into_iter()
        .max_by(|a, b| a.x.total_cmp(&b.x))
        .unwrap();
    ui.hover_at(position);
    ui.step();
    evidence(&mut ui, "import-hover", mode);
    ui.event(Event::PointerButton {
        pos: position,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Default::default(),
    });
    ui.step();
    evidence(&mut ui, "import-pressed", mode);
    // Новый context: held pointer не переносится в состояние unavailable.
    let mut ui = harness(
        FixtureId::EmptyProject,
        Vec2::new(1360.0, 780.0),
        UiScale::Percent100,
    );
    disable_analysis(&mut ui);
    evidence(&mut ui, "import-disabled", mode);
    let mut ui = harness(
        FixtureId::Demo,
        Vec2::new(1360.0, 780.0),
        UiScale::Percent100,
    );
    ui.get_by_label("Captions").click();
    ui.remove_cursor();
    settle(&mut ui);
    evidence(&mut ui, "captions-selected", mode);
}

#[test]
fn control_states_raster_regressions() {
    interaction_gallery(Evidence::Compare);
}

#[test]
fn unavailable_primary_import_preserves_document_and_history() {
    let mut ui = harness(
        FixtureId::EmptyProject,
        Vec2::new(1200.0, 640.0),
        UiScale::Percent150,
    );
    ui.state_mut().attach_save_flow(
        Box::new(crate::project_file::AtomicProjectWriter),
        Box::new(ImportPicker),
    );
    disable_analysis(&mut ui);
    let document = ui.state().document().clone();
    let saved = ui.state().controller.save_state();
    let position = super::tests::text_centers(&ui.output().shapes, "Import")
        .into_iter()
        .max_by(|a, b| a.x.total_cmp(&b.x))
        .unwrap();
    ui.hover_at(position);
    ui.event(Event::PointerButton {
        pos: position,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Default::default(),
    });
    ui.step();
    ui.event(Event::PointerButton {
        pos: position,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Default::default(),
    });
    settle(&mut ui);
    assert_eq!(ui.state().document(), &document);
    assert_eq!(ui.state().controller.save_state(), saved);
    assert!(
        ui.state().imports.jobs().is_empty(),
        "disabled tile must not open the picker and queue analysis"
    );
}

#[test]
fn failed_primary_import_keeps_a_live_retry_control() {
    use crate::session::works::fake::FileAnswer;
    let mut ui = harness(
        FixtureId::EmptyProject,
        Vec2::new(1360.0, 780.0),
        UiScale::Percent100,
    );
    ui.state_mut().attach_save_flow(
        Box::new(crate::project_file::AtomicProjectWriter),
        Box::new(ImportPicker),
    );
    ui.state().fake_files.answer(FileAnswer::Unreadable);
    let position = super::tests::text_centers(&ui.output().shapes, "Import")
        .into_iter()
        .max_by(|a, b| a.x.total_cmp(&b.x))
        .unwrap();
    ui.hover_at(position);
    ui.event(Event::PointerButton {
        pos: position,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Default::default(),
    });
    ui.step();
    ui.event(Event::PointerButton {
        pos: position,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Default::default(),
    });
    settle(&mut ui);
    let failed = ui.state().imports.jobs().first().unwrap().id();
    assert!(ui.state().imports.jobs()[0].failure().is_some());
    assert!(ui.state().document().media_sources().is_empty());
    // Failed import не считается empty library: Retry остаётся настоящим, не скрытым за tile.
    // Теперь файл читается; повтор должен дойти до painted source.
    ui.state().fake_files.answer(FileAnswer::Read);
    ui.get_by_label(crate::ui::notices::CARD_RETRY_LABEL)
        .click();
    settle(&mut ui);
    assert!(ui.state().imports.get(failed).is_none());
    assert_eq!(ui.state().document().media_sources().len(), 1);
    assert!(super::tests::text_center(&ui.output().shapes, "visual-import.mp4").is_some());
}

#[test]
fn raster_gate_rejects_a_changed_import_control() {
    let directory = crate::test_support::TempDir::new("visual-negative");
    let name = "empty-1360x780-100";
    std::fs::copy(
        Path::new(GOLDENS).join(format!("{name}.png")),
        directory.path().join(format!("{name}.png")),
    )
    .unwrap();
    let mut ui = harness(
        FixtureId::EmptyProject,
        Vec2::new(1360.0, 780.0),
        UiScale::Percent100,
    );
    // Меняем настоящий control, а не test helper: его размер должен нарушить raster baseline.
    ui.state_mut()
        .config
        .widget_layout
        .import_tile
        .expanded_height += 8.0;
    settle(&mut ui);
    let result = ui.try_snapshot_options(
        name,
        &SnapshotOptions::new()
            .output_path(directory.path())
            .threshold(0.6)
            .max_failed_pixels(0),
    );
    assert!(
        matches!(result, Err(egui_kittest::SnapshotError::Diff { .. })),
        "a changed control must fail with a pixel diff, not update the golden or fail to render: {result:?}"
    );
}
