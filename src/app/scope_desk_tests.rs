//! Приборы от кадра проигрывателя до экрана: настоящая видеокарта и настоящее окно.
use super::super::editing_tests::Window;
use super::*;
use crate::engine::playback::DeviceFrame;
use crate::media::FramePicture;
use crate::painter::{Finish, Painter};
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable as _;
use gpu::{Format, Purpose};
use media_engine::test_support::gpu;
use std::time::{Duration, Instant};

/// Окно, в котором приборы считает видеокарта, а кадр наполовину белый, наполовину серый.
pub(in crate::app) fn window() -> Window {
    let mut window = Window::new();
    measures_on_card(&mut window);
    show(&mut window, [255, 128]);
    window
}

/// Дальше приборы и образец в этом окне считает видеокарта, а кадры даёт проверка.
pub(in crate::app) fn measures_on_card(window: &mut Window) {
    let painter = Painter::new(gpu(), Format::Rgba8, Finish::Repeatable).unwrap();
    let session = GpuSession {
        gpu: gpu(),
        textures: Arc::new(GpuTextures::new(painter)),
        wake: Arc::new(|| {}),
    };
    window.app().scopes = ScopeDesk::on_gpu(&session);
    window.app().samples = super::super::sample_desk::SampleDesk::on_gpu(&session);
    window.app().frames = super::super::presentation::FramePresentation::new(
        super::super::presentation::PictureLoader::new(session.textures),
    );
    // Дальше кадры даёт только тест.
    window.app().fake_playback().state().delivers_frames = false;
}

fn halves(levels: [u8; 2]) -> gpu::Texture {
    painted(levels.map(|level| [level; 3]))
}

/// Картинка из двух цветов: левая половина и правая.
pub(in crate::app) fn painted([left, right]: [[u8; 3]; 2]) -> gpu::Texture {
    let row: Vec<u8> = (0..64)
        .flat_map(|x| {
            let [red, green, blue] = if x < 32 { left } else { right };
            [red, green, blue, 255]
        })
        .collect();
    let size = PixelSize {
        width: 64,
        height: 36,
    };
    let points = row.repeat(36);
    gpu()
        .upload_texture(Purpose::Source, size.into(), Format::Rgba8, &points, 64 * 4)
        .unwrap()
}

/// Показывает кадр: левая половина серого цвета `left`, правая — `right`.
fn show(window: &mut Window, levels: [u8; 2]) {
    show_with_views(window, levels, &[]);
}

/// То же вместе с другими видами кадра.
fn show_with_views(window: &mut Window, levels: [u8; 2], views: &[(LookPurpose, [u8; 2])]) {
    let views = views.iter();
    let views = views.map(|(purpose, levels)| (*purpose, halves(*levels)));
    show_pictures(window, halves(levels), views.collect());
}

pub(in crate::app) fn show_pictures(
    window: &mut Window,
    texture: gpu::Texture,
    views: Vec<(LookPurpose, gpu::Texture)>,
) {
    let views = views.into_iter();
    let views = views
        .map(|(purpose, picture)| (purpose.tag(), picture))
        .collect();
    let context = window.harness.ctx.clone();
    let at = crate::engine::to_media_time(window.app().shown_moment());
    let frame = DeviceFrame {
        is_rough: false,
        lacking: Default::default(),
        picture: FramePicture::Gpu(texture),
        at,
        issues: Vec::new(),
        views,
        trace: trace::FrameTrace::UNKNOWN,
        snaps: None,
    };
    window.app().frames.present(&context, frame);
    window.settle();
}

pub(in crate::app) fn wait(window: &mut Window, ready: impl Fn(&ScopesState) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !ready(&window.harness.state().state.scopes) {
        assert!(Instant::now() < deadline, "приборы не дождались видеокарты");
        std::thread::sleep(Duration::from_millis(1));
        window.harness.step();
    }
}

fn press(window: &mut Window, label: &str) {
    let role = Role::Button;
    window.harness.get_by_role_and_label(role, label).click();
    window.settle();
}

fn has(window: &Window, label: &str) -> bool {
    window.harness.query_by_label_contains(label).is_some()
}

#[test]
fn the_button_puts_scopes_in_place_of_the_library_and_back() {
    let mut window = window();
    assert!(has(&window, "Import"));
    assert!(window.app().state.scopes.shown.traces.is_empty());
    press(&mut window, "Scopes");
    assert!(!has(&window, "Import"));
    wait(&mut window, |scopes| scopes.shown.lost.is_some());
    let scopes = &window.app().state.scopes;
    assert_eq!(scopes.shown.traces.len(), 3);
    let lost = scopes.shown.lost.unwrap();
    assert_eq!((lost.burnt, lost.crushed), (0.5, 0.0));
    window.settle();
    assert!(has(&window, "50% burnt out"));
    press(&mut window, "Scopes");
    assert!(has(&window, "Import"));
    // Невидимые приборы видеокарту не занимают.
    assert!(window.app().state.scopes.shown.traces.is_empty());
}

/// Новый кадр меняет и след, и предупреждение, а прежний кадр заново не считается.
#[test]
fn scopes_follow_the_frame_on_the_screen() {
    let mut window = window();
    press(&mut window, "Scopes");
    wait(&mut window, |scopes| scopes.shown.lost.is_some());
    let trace = |window: &mut Window| window.app().state.scopes.shown.traces.clone();
    let first = trace(&mut window);
    window.settle();
    assert_eq!(trace(&mut window), first);
    show(&mut window, [0, 128]);
    assert_ne!(trace(&mut window), first);
    wait(&mut window, |scopes| {
        scopes.shown.lost.is_some_and(|lost| lost.crushed == 0.5)
    });
}

#[test]
fn the_warning_and_false_color_are_drawn_over_the_picture() {
    let mut window = window();
    press(&mut window, "Scopes");
    wait(&mut window, |scopes| scopes.shown.lost.is_some());
    window.settle();
    press(&mut window, "50% burnt out");
    let shown = |window: &mut Window| {
        let scopes = &window.app().state.scopes;
        (scopes.reading, scopes.shown.over_picture.is_some())
    };
    assert_eq!(shown(&mut window), (PictureReading::Extremes, true));
    press(&mut window, "False color");
    assert_eq!(shown(&mut window), (PictureReading::FalseColor, true));
    assert!(has(&window, "middle gray"));
    press(&mut window, "False color");
    assert_eq!(shown(&mut window), (PictureReading::None, false));
    // Вместе с панелью уходит и вид поверх кадра: выключить его было бы нечем.
    press(&mut window, "False color");
    press(&mut window, "Scopes");
    assert_eq!(shown(&mut window), (PictureReading::None, false));
}

/// Указатель на кадре узнаёт цвет точки, а подсказка называет его словами.
#[test]
fn the_pointer_reads_the_color_of_the_picture() {
    let mut window = window();
    press(&mut window, "Scopes");
    let center = window.harness.ctx.content_rect().center();
    // Середина просмотра: левее неё кадр белый, правее серый.
    let player = window.harness.get_by_label("Player").rect();
    let at = egui::pos2(center.x, player.bottom() + 150.0);
    for (offset, level) in [(-60.0, 1.0), (60.0, 128.0 / 255.0)] {
        let place = at + egui::vec2(offset, 0.0);
        window.harness.event(egui::Event::PointerMoved(place));
        window.settle();
        wait(&mut window, |scopes| {
            scopes
                .shown
                .probed
                .is_some_and(|color| (color[0] - level).abs() < 0.01)
        });
    }
    window.harness.event(egui::Event::PointerGone);
    window.settle();
    assert_eq!(window.app().state.scopes.shown.probed, None);
}

/// Пока крутят ручку, поверх кадра стоит подходящий ей прибор; отпустили — его нет.
#[test]
fn the_small_scope_lives_while_a_knob_is_turned() {
    let mut window = window();
    let clip = window.video(0);
    window.app().state.select_clip(clip);
    window.settle();
    window.open_inspector_tab("Color");
    for (knob, kind) in [
        ("Exposure", ScopeKind::Waveform),
        ("Saturation", ScopeKind::Vectorscope),
    ] {
        let slider = window.harness.get_by_role_and_label(Role::Slider, knob);
        let at = slider.rect().center();
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        window.harness.event(egui::Event::PointerMoved(at));
        window.harness.event(button(true));
        window.settle();
        let shown = &window.app().state.scopes;
        assert_eq!(shown.adjusting, Some(kind));
        assert!(shown.shown.traces.contains_key(&ScopePlace::Picture));
        window.harness.event(button(false));
        window.settle();
        let shown = &window.app().state.scopes;
        assert!(shown.adjusting.is_none() && shown.shown.traces.is_empty());
    }
}

/// Протянутое по волне выделение показывает эти места на кадре, щелчок его снимает.
#[test]
fn a_range_dragged_on_the_waveform_is_shown_on_the_picture() {
    let mut window = window();
    press(&mut window, "Scopes");
    let title = window.harness.get_by_label_contains("Waveform").rect();
    let from = title.left_bottom() + egui::vec2(100.0, 40.0);
    window.harness.drag_at(from);
    window.harness.step();
    window
        .harness
        .event(egui::Event::PointerMoved(from + egui::vec2(0.0, 50.0)));
    window.settle();
    window.harness.drop_at(from + egui::vec2(0.0, 50.0));
    window.settle();
    let scopes = &window.app().state.scopes;
    let PictureReading::Range(range) = scopes.reading else {
        panic!("выделения нет: {:?}", scopes.reading);
    };
    let [low, high] = range.brightness;
    assert!(low < high && high < 1.0 && scopes.shown.over_picture.is_some());
    window.click_at(from, egui::PointerButton::Primary, egui::Modifiers::NONE);
    assert_eq!(window.app().state.scopes.reading, PictureReading::None);
}

/// Меню «что измерять» заказывает проигрывателю другой вид кадра, и приборы считают его.
#[test]
fn scopes_measure_what_the_menu_says() {
    let mut window = window();
    let clip = window.video(0);
    let correction = crate::editor::EditorCommand::AddClipEffect {
        clip,
        kind: crate::model::effects::BuiltInEffect::Correction.into(),
        placement: crate::model::creative::EffectPlacement::First,
    };
    window.app().controller.apply(correction).unwrap();
    window.app().state.select_clip(clip);
    window.settle();
    let ordered = |window: &mut Window| -> Vec<_> {
        let device = window.app().fake_playback();
        let state = device.state();
        state.views.iter().map(|view| view.tag).collect()
    };
    assert_eq!(ordered(&mut window), [], "приборы закрыты");
    press(&mut window, "Scopes");
    assert_eq!(ordered(&mut window), [LookPurpose::Before.tag()]);
    press(&mut window, "Result");
    press(&mut window, "Source clip");
    assert_eq!(ordered(&mut window), [LookPurpose::Measured.tag()]);

    // Сам кадр без пересвета, а исходник наполовину белый.
    show_with_views(
        &mut window,
        [100, 100],
        &[(LookPurpose::Measured, [255, 100])],
    );
    wait(&mut window, |scopes| {
        scopes.shown.lost.is_some_and(|lost| lost.burnt == 0.5)
    });
    press(&mut window, "Source");
    press(&mut window, "Only inside this correction");
    let both = [LookPurpose::Measured.tag(), LookPurpose::Reach.tag()];
    assert_eq!(ordered(&mut window), both);
    show_with_views(
        &mut window,
        [100, 100],
        &[
            (LookPurpose::Measured, [255, 100]),
            (LookPurpose::Reach, [255, 0]),
        ],
    );
    wait(&mut window, |scopes| {
        scopes.shown.lost.is_some_and(|lost| lost.burnt == 1.0)
    });
    // Кадр не с выбранного клипа: место правки в нём не ищут.
    window.app().state.clear_selection();
    window.settle();
    wait(&mut window, |scopes| {
        scopes.shown.lost.is_some_and(|lost| lost.burnt == 0.5)
    });
    press(&mut window, "Scopes");
    assert_eq!(
        ordered(&mut window),
        [],
        "закрытые приборы ничего не просят"
    );
}
