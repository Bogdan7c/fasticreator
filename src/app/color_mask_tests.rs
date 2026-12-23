//! Маска по цвету в живом окне: цвет под указателем узнаёт видеокарта, маску меняет мышь, а
//! прибор превращает выделенное в маску.
use super::super::{
    editing_tests::Window,
    frame_looks::LookPurpose,
    random_edits_tests::drag,
    scope_desk::tests::{painted, show_pictures, window as window_on_gpu},
};
use crate::{
    engine::{FrameLook, Unapplied},
    model::{
        creative::{EffectInstance, EffectKind, EffectPlacement},
        effects::BuiltInEffect,
        ids::ClipId,
        mask::{Mask, MaskOperation, MaskParameter, WHOLE_CIRCLE},
    },
    state::scopes::PictureReading,
};
use egui::{Event, Key, Modifiers, PointerButton, Pos2, accesskit::Role, vec2};
use egui_kittest::kittest::Queryable as _;
use media_engine::color_range::hue_degrees;
use std::time::{Duration, Instant};

const ADD: &str = "Limit the effect with a mask";
const BRICK: [u8; 3] = [190, 80, 60];
const TEAL: [u8; 3] = [50, 150, 160];

/// Клип с коррекцией, открытой на вкладке Color.
fn corrected() -> (Window, ClipId) {
    let mut window = window_on_gpu();
    window.harness.set_size(vec2(1600.0, 1000.0));
    let clip = window.video(0);
    window.app().state.select_clip(clip);
    let correction = EffectKind::from(BuiltInEffect::Correction);
    window
        .app()
        .place_effect(clip, correction, EffectPlacement::Last);
    window.settle();
    (window, clip)
}

/// Фигуру выбирает мышь: меню закрывает только настоящий щелчок.
fn add(window: &mut Window, shape: &str) {
    // Инспектор мог прокрутиться к прошлой маске.
    window.harness.get_by_label(ADD).scroll_to_me();
    window.settle();
    window.click(ADD);
    let at = window.harness.get_by_label(shape).rect().center();
    window.click_at(at, PointerButton::Primary, Modifiers::NONE);
}

fn switch_place(window: &mut Window) {
    let switch = window
        .harness
        .get_by_role_and_label(Role::CheckBox, "Show mask");
    switch.click();
    window.settle();
}

fn effects(window: &Window, clip: ClipId) -> Vec<EffectInstance> {
    let document = window.harness.state().controller.document();
    document.clip(clip).unwrap().effects().instances().to_vec()
}

fn masks(window: &Window, clip: ClipId) -> Vec<Mask> {
    let effects = effects(window, clip);
    let last = effects.last().expect("на клипе есть коррекция");
    last.masks().masks().to_vec()
}

fn number(mask: &Mask, parameter: MaskParameter) -> f32 {
    mask.values().get(parameter)
}

/// На входе эффекта слева кирпичный, справа бирюзовый; сам кадр серый.
fn see(window: &mut Window) {
    let gray = painted([[128; 3]; 2]);
    let views = vec![
        (LookPurpose::ToolInput, painted([BRICK, TEAL])),
        (LookPurpose::MaskPlace, painted([[255; 3], [0; 3]])),
    ];
    show_pictures(window, gray, views);
}

fn spot(window: &Window, side: f32) -> Pos2 {
    let stage = window.harness.get_by_label("Mask on the frame").rect();
    stage.center() + vec2(100.0 * side, 0.0)
}

/// Нажимает на `side` половину кадра, ведёт вправо на `path` и ждёт, пока видеокарта ответит.
fn pick(window: &mut Window, side: f32, path: f32, modifiers: Modifiers) {
    let at = spot(window, side);
    window.harness.event(Event::PointerMoved(at));
    window.harness.step();
    let route: Vec<_> = (path > 0.0)
        .then_some(at + vec2(path, 0.0))
        .into_iter()
        .collect();
    drag(window, at, &route, modifiers);
    let deadline = Instant::now() + Duration::from_secs(20);
    while window.app().state.mask_tool.pick().is_some() {
        assert!(Instant::now() < deadline, "цвет не пришёл");
        window.harness.step();
        std::thread::sleep(Duration::from_millis(1));
    }
    window.settle();
}

fn hue([red, green, blue]: [u8; 3]) -> f32 {
    hue_degrees([red, green, blue].map(|part| f32::from(part) / 255.0))
}

/// Мешает ли маске оттенок `color`.
fn takes_hue(mask: &Mask, color: [u8; 3]) -> bool {
    let away = hue(color) - number(mask, MaskParameter::Hue);
    let away = (away + 180.0).rem_euclid(360.0) - 180.0;
    away.abs() <= number(mask, MaskParameter::HueWidth) / 2.0
}

fn wanted(window: &Window) -> Vec<LookPurpose> {
    let looks = window.harness.state().wanted_looks();
    looks.iter().map(|wanted| wanted.purpose).collect()
}

#[test]
fn a_click_on_the_picture_chooses_the_colour() {
    let (mut window, clip) = corrected();
    add(&mut window, "Color range");
    let added = masks(&window, clip);
    assert_eq!(number(&added[0], MaskParameter::HueWidth), WHOLE_CIRCLE);
    // Цвет берётся у картинки до эффекта, а место маски видно на кадре.
    let looks = window.app().wanted_looks();
    let input = looks.iter().find_map(|wanted| match &wanted.look {
        FrameLook::ToolInput(input) => Some(input.not_yet_applied.clone()),
        _ => None,
    });
    assert_eq!(input, Some(Unapplied::WholeEffect));
    assert!(wanted(&window).contains(&LookPurpose::MaskPlace));
    see(&mut window);
    pick(&mut window, -1.0, 0.0, Modifiers::NONE);
    let brick = masks(&window, clip).remove(0);
    assert!(takes_hue(&brick, BRICK) && !takes_hue(&brick, TEAL));
    see(&mut window);
    pick(&mut window, 1.0, 0.0, Modifiers::SHIFT);
    let both = masks(&window, clip).remove(0);
    assert!(takes_hue(&both, BRICK) && takes_hue(&both, TEAL));
    // Каждое нажатие — одна отмена.
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(masks(&window, clip), [brick]);
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(masks(&window, clip), added);
}

#[test]
fn a_longer_pull_takes_more_colours() {
    let (mut window, clip) = corrected();
    add(&mut window, "Color range");
    see(&mut window);
    let mut width = |path| {
        pick(&mut window, -1.0, path, Modifiers::NONE);
        see(&mut window);
        number(&masks(&window, clip)[0], MaskParameter::HueWidth)
    };
    let (click, pull) = (width(0.0), width(120.0));
    assert!(pull > click + 60.0, "{click} {pull}");
}

#[test]
fn the_place_of_the_mask_is_shown_until_it_is_switched_off() {
    let (mut window, _) = corrected();
    add(&mut window, "Color range");
    see(&mut window);
    window.settle();
    assert!(window.app().state.scopes.shown.over_picture.is_some());
    // Вид, включённый в панели приборов, важнее затемнения.
    let shown = |window: &mut Window| window.app().shown_reading();
    assert_eq!(shown(&mut window), PictureReading::Place);
    window.app().state.scopes.reading = PictureReading::FalseColor;
    assert_eq!(shown(&mut window), PictureReading::FalseColor);
    window.app().state.scopes.reading = PictureReading::None;
    switch_place(&mut window);
    assert!(!wanted(&window).contains(&LookPurpose::MaskPlace));
    switch_place(&mut window);
    assert!(wanted(&window).contains(&LookPurpose::MaskPlace));
    window.click("Finish mask");
    assert!(wanted(&window).is_empty());
}

/// Цвет перед самим клипом взять негде: такую маску предлагает только эффект.
#[test]
fn a_clip_itself_is_not_offered_a_colour_range() {
    let (mut window, _) = corrected();
    window.open_inspector_tab("Video");
    window.click("Add mask");
    assert!(window.harness.query_by_label("Contour").is_some());
    assert!(window.harness.query_by_label("Color range").is_none());
}

#[test]
fn a_selection_on_the_scope_becomes_a_correction_with_a_mask() {
    let (mut window, clip) = corrected();
    window.click("Scopes");
    see(&mut window);
    let title = window.harness.get_by_label("Waveform").rect();
    let top = title.left_bottom() + vec2(100.0, 40.0);
    drag(&mut window, top, &[top + vec2(0.0, 50.0)], Modifiers::NONE);
    window.settle();
    window.click("Make mask");
    window.settle();
    // Готовую картинку видит только последняя правка: маска ложится на новую.
    let after = effects(&window, clip);
    assert_eq!(after.len(), 2);
    let made = masks(&window, clip).remove(0);
    let [low, high] = [MaskParameter::BrightnessFrom, MaskParameter::BrightnessTo]
        .map(|parameter| number(&made, parameter));
    assert!(low > 1.0 && high < 99.0 && high - low > 5.0, "{low} {high}");
    assert_eq!(number(&made, MaskParameter::HueWidth), WHOLE_CIRCLE);
    assert_eq!(window.app().state.mask_tool.edited(), Some(made.id()));
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(effects(&window, clip).len(), 1, "правка и маска — один шаг");
}

#[test]
fn a_colour_added_to_a_shape_keeps_only_their_common_place() {
    let (mut window, clip) = corrected();
    add(&mut window, "Circle");
    add(&mut window, "Color range");
    let operations: Vec<_> = masks(&window, clip)
        .iter()
        .map(|mask| mask.settings().operation)
        .collect();
    assert_eq!(operations, [MaskOperation::Add, MaskOperation::Intersect]);
}
