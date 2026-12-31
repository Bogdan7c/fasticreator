//! Поверхность под рукой в настоящем окне: подсветка, щелчок, размер прокруткой, углы сами.
use super::{
    super::{
        cutout_desk::tests::heard,
        editing_tests::{PRIMARY, Window, seconds},
        tracking_desk::tests::{
            FRAMES, NOTHING, answer, choose, draw_box, objects, order_count, ordered, sightings,
            titled,
        },
    },
    *,
};
use crate::{
    engine::{mask_making::fake::MakingProgress, object_tracking::fake::TrackingProgress},
    model::{ids::ObjectId, tracking::projected},
};
use egui::{Event, Key, Modifiers, MouseWheelUnit, Pos2, TouchPhase, Vec2};
use egui_kittest::kittest::{By, Queryable as _};
use media_engine::{error::EngineError, timeline::Veil, tracking::Sighting};
use model_store::Presence;
use projection::{Projection, Quad};

const LABEL: Quad = Quad([[-0.1, -0.06], [0.1, -0.03], [0.1, 0.05], [-0.1, 0.08]]);
const BOX: Quad = Quad([[-0.3, -0.2], [0.3, -0.1], [0.3, 0.15], [-0.3, 0.25]]);

/// Титр над роликом; обе сети на диске, под любой точкой этикетка и коробка с ней.
fn ready() -> (Window, ClipId) {
    let (mut window, title) = titled();
    for model in ["edgetam", "da3-base"] {
        window.app().puts_model(model, Presence::Ready);
    }
    window.app().fake_surfaces.will_find(&[LABEL, BOX], 0);
    (window, title)
}

/// Плеер должен постоять на кадре, иначе разбирать его рано.
fn wait(window: &mut Window) {
    for _ in 0..40 {
        window.harness.step();
    }
}

fn is_shown(window: &Window, text: &str) -> bool {
    let text = By::new().label_contains(text);
    window.harness.query(text).is_some()
}

fn middle(window: &Window) -> Pos2 {
    let frame = window.harness.get_by_label("Object on the frame").rect();
    frame.center()
}

fn click(window: &mut Window, pos: Pos2) {
    window.harness.event(Event::PointerMoved(pos));
    window.harness.step();
    for pressed in [true, false] {
        window.harness.event(Event::PointerButton {
            pos,
            button: PRIMARY,
            pressed,
            modifiers: Modifiers::NONE,
        });
        window.harness.step();
    }
    window.settle();
}

/// Поверхность едет вправо вместе с предметом, а рамка трекера — её прямоугольник.
fn finish(window: &mut Window) {
    let outline = ordered(window).outline;
    let sighted = sightings(FRAMES).into_iter().map(|sighting| Sighting {
        surface: Quad::upright(
            [0, 1].map(|axis| outline.center[axis] + sighting.center[axis]),
            outline.size,
        ),
        ..sighting
    });
    let found = TrackingProgress {
        sightings: sighted.collect(),
        share: 1.0,
        outcome: Some(Ok(())),
    };
    answer(window, found);
}

fn surface(window: &Window, object: ObjectId) -> Option<Corners> {
    let objects = window.harness.state().document().tracked_objects();
    let object = objects.get(object).unwrap();
    object.surface().main().map(|key| key.corners)
}

fn worst(first: Corners, second: Corners) -> f32 {
    let away = first.0.iter().zip(second.0);
    away.map(|(one, other)| one.minus(other).length())
        .fold(0.0, f32::max)
}

/// Накидка, которую готовят прямо сейчас.
fn veiling(window: &mut Window) -> Option<std::sync::Arc<Veil>> {
    heard(window);
    window.app().fake_masks.state().veiling.first().cloned()
}

#[test]
fn a_click_on_a_surface_tracks_it_and_lays_the_title_there_in_one_undo() {
    let (mut window, title) = ready();
    window.app().fake_surfaces.state().is_slow = true;
    choose(&mut window, NOTHING, "Track an object…");
    wait(&mut window);
    assert!(is_shown_hint(&window, SurfacePhase::Looking { share: 0.4 }));
    {
        let state = window.app().fake_surfaces.state();
        let order = state.order.as_ref().expect("кадр разглядывают");
        assert!(order.file.ends_with("street.mp4"));
        assert!(order.relief.ends_with("da3-base"));
        assert!(order.cutout.as_ref().unwrap().ends_with("edgetam"));
    }
    // Щёлкнуть можно и раньше, чем кадр разглядят: ответ догонит.
    let middle = middle(&window);
    click(&mut window, middle);
    assert_eq!(order_count(&mut window), 0);
    window.app().fake_surfaces.state().is_slow = false;
    window.settle();
    let outline = ordered(&mut window).outline;
    assert!(
        outline.center[0].abs() < 0.02 && (outline.size[0] - 0.2).abs() < 0.01,
        "{outline:?}"
    );
    let before = {
        let document = window.harness.state().document();
        document.clip(title).unwrap().clone()
    };
    finish(&mut window);
    let object = objects(&window)[0].0;
    assert!(worst(surface(&window, object).unwrap(), LABEL.into()) < 1e-5);
    // Середина титра — на середине этикетки, а сам он поместился внутрь.
    let document = &window.harness.state().controller.known();
    let clip = document.clip(title).unwrap();
    assert!(clip.follow().is_some_and(|follow| follow.surface));
    let sights = document.sights_of(title, document.knowledge());
    let area = window.harness.state().laid_area(title, Time::ZERO).unwrap();
    let look = clip.shown_style_at(Time::ZERO, &sights);
    let laid = clip.laid_at(Time::ZERO, &sights);
    let width = document.settings().frame_size().width() as f32;
    let square = Quad::upright([0.0, 0.0], [1.0, 1.0]);
    let to_label = Projection::between(
        &square,
        &LABEL.map(|corner| corner.map(|at| at * f64::from(width))),
    );
    let back = to_label.unwrap().back().unwrap();
    for (x, y) in [
        (-0.5, -0.5),
        (0.5, -0.5),
        (0.5, 0.5),
        (-0.5, 0.5),
        (0.0, 0.0),
    ] {
        let own = area
            .center
            .plus(MaskVector::new(area.size.x * x, area.size.y * y));
        let own = own.times(look.scale / 100.0).turned(look.rotation);
        let shown = projected(&laid, MaskVector::new(look.pos_x, look.pos_y).plus(own)).unwrap();
        let on_label = projected(&back, shown).unwrap();
        assert!(
            on_label.x.abs() < 0.5 && on_label.y.abs() < 0.5,
            "{on_label:?}"
        );
        if (x, y) == (0.0, 0.0) {
            assert!(on_label.length() < 0.02, "{on_label:?}");
        }
    }
    window.press(Modifiers::CTRL, Key::Z);
    assert!(objects(&window).is_empty());
    let document = window.harness.state().document();
    assert_eq!(document.clip(title).unwrap(), &before);
}

fn is_shown_hint(window: &Window, phase: SurfacePhase) -> bool {
    window.harness.state().state.track_tool.surfaces.phase == phase
}

#[test]
fn the_wheel_chooses_a_larger_surface_and_a_drag_still_draws_a_box() {
    let (mut window, _) = ready();
    choose(&mut window, NOTHING, "Track an object…");
    wait(&mut window);
    let middle = middle(&window);
    window.harness.event(Event::PointerMoved(middle));
    window.settle();
    let highlighted = |window: &Window| {
        let surfaces = &window.harness.state().state.track_tool.surfaces;
        Quad::from(surfaces.current().expect("подсвечена").on_picture).area()
    };
    let small = highlighted(&window);
    window.harness.event(Event::MouseWheel {
        unit: MouseWheelUnit::Line,
        delta: Vec2::new(0.0, 1.0),
        phase: TouchPhase::Move,
        modifiers: Modifiers::NONE,
    });
    window.settle();
    assert!(highlighted(&window) > small * 3.0);
    // Рамка важнее: протяжка поверхность не берёт.
    draw_box(&mut window);
    window.settle();
    finish(&mut window);
    let object = objects(&window)[0].0;
    assert_eq!(surface(&window, object), None);
    // Инструмент закрыт: кадр больше не держим.
    assert!(window.app().fake_surfaces.state().order.is_none());
}

#[test]
fn without_the_model_the_frame_is_left_alone_and_a_box_works() {
    let (mut window, _) = ready();
    window.app().puts_model("da3-base", Presence::Absent);
    choose(&mut window, NOTHING, "Track an object…");
    wait(&mut window);
    let middle = middle(&window);
    click(&mut window, middle);
    assert!(window.app().fake_surfaces.state().order.is_none());
    assert_eq!(order_count(&mut window), 0);
    draw_box(&mut window);
    window.settle();
    assert_eq!(order_count(&mut window), 1);
}

#[test]
fn a_place_without_a_surface_is_told_and_the_tool_stays() {
    let (mut window, _) = ready();
    window.app().fake_surfaces.will_find(&[], 0);
    choose(&mut window, NOTHING, "Track an object…");
    wait(&mut window);
    let middle = middle(&window);
    click(&mut window, middle);
    assert!(is_shown(&window, "No flat surface here"));
    assert_eq!(order_count(&mut window), 0);
    assert!(window.harness.state().state.track_tool.is_drawing());
}

#[test]
fn corners_find_the_surface_themselves_and_the_title_fills_it() {
    let (mut window, title) = ready();
    choose(&mut window, NOTHING, "Track an object…");
    draw_box(&mut window);
    window.settle();
    finish(&mut window);
    let object = objects(&window)[0].0;
    window.click("Follow surface");
    window.seek(1.0);
    window.click("Fit to surface…");
    wait(&mut window);
    let own = surface(&window, object).expect("углы встали сами");
    // На первой секунде предмет сдвинулся на сотую: в первом кадре углы стоят левее.
    let there = Quad::from(own.map(|corner| corner.plus(MaskVector::new(0.01, 0.0))));
    assert!(worst(there.into(), LABEL.into()) < 2e-3, "{own:?}");
    window.click("Fit a larger surface");
    let larger = surface(&window, object).unwrap();
    assert!(Quad::from(larger).area() > Quad::from(own).area() * 3.0);
    window.click("Fit a smaller surface");
    assert!(worst(surface(&window, object).unwrap(), own) < 1e-6);
    window.press(Modifiers::CTRL, Key::Z);
    assert!(worst(surface(&window, object).unwrap(), larger) < 1e-6);
    window.click("Fit a smaller surface");
    window.click("Finish fitting corners");

    window.click("Fill surface");
    let document = &window.harness.state().controller.known();
    let clip = document.clip(title).unwrap();
    let at = seconds(1.0);
    let sights = document.sights_of(title, document.knowledge());
    let (look, laid) = (clip.shown_style_at(at, &sights), clip.laid_at(at, &sights));
    let area = window.harness.state().laid_area(title, at).unwrap();
    let width = document.settings().frame_size().width() as f32;
    let corners = [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)].map(|(x, y)| {
        let own = area
            .center
            .plus(MaskVector::new(area.size.x * x, area.size.y * y));
        let (across, down) = (look.scale_x() / 100.0, look.scale_y() / 100.0);
        let own = MaskVector::new(own.x * across, own.y * down).turned(look.rotation);
        projected(&laid, MaskVector::new(look.pos_x, look.pos_y).plus(own)).unwrap()
    });
    let known = Corners::from(LABEL).map(|corner| corner.times(width));
    let miss = worst(Corners(corners), known);
    assert!(miss < 6.0, "буквы достают до углов: промах {miss} пикселя");
}

#[test]
fn a_title_goes_behind_what_passes_in_front_of_its_surface() {
    let (mut window, title) = ready();
    choose(&mut window, NOTHING, "Track an object…");
    wait(&mut window);
    let middle = middle(&window);
    click(&mut window, middle);
    finish(&mut window);
    assert!(veiling(&mut window).is_none(), "само не включается");

    window.click("Follow go behind");
    {
        let veil = veiling(&mut window).expect("накидку готовят");
        assert_eq!(window.app().state.selection().clips(), [title]);
        assert!(veil.source.ends_with("street.mp4"));
        assert_eq!(veil.frames.len(), FRAMES as usize);
        // Поверхность — этикетка, по которой щёлкнули, а не рамка трекера.
        let first = Corners::from(veil.frames[0].surface);
        assert!(worst(first, LABEL.into()) < 1e-3, "{first:?}");
        let hidden = veil.frames.iter().filter(|frame| !frame.is_sure);
        assert_eq!(
            hidden.count(),
            30,
            "спрятанный предмет чистой поверхности не покажет"
        );
    }
    assert!(is_shown(&window, "Studying the surface… 0%"));
    let failure = MakingProgress::Failed(EngineError::SurfaceChanges);
    window.app().fake_masks.state().veil_progress = Some(failure);
    window.wait_until("причины", |window| {
        is_shown(window, "The surface itself changes here")
    });
    let updated = |window: &mut Window| window.app().fake_playback().state().updated;
    let before = updated(&mut window);
    window.app().fake_masks.state().veil_progress = Some(MakingProgress::Ready);
    // Кеш очистили: за накидку берутся заново.
    window.app().engine_ports.afresh().all();
    window.wait_until("готовой накидки", |window| {
        !is_shown(window, "itself changes") && !is_shown(window, "Studying the")
    });
    heard(&mut window);
    // Документ прежний, но кадр на экране пора нарисовать заново: иначе рука осталась бы под титром.
    assert_eq!(updated(&mut window), before + 1);
    window.settle();
    assert_eq!(updated(&mut window), before + 1, "и только один раз");
    assert!(!is_shown(&window, "Studying the") && !is_shown(&window, "itself changes"));

    // Без поверхности закрывать нечего, а выбор остаётся до следующего раза.
    window.app().fake_masks.state().veil_progress = None;
    window.app().engine_ports.afresh().all();
    assert!(veiling(&mut window).is_some());
    window.click("Follow surface");
    assert!(veiling(&mut window).is_none());
    window.click("Follow surface");
    window.click("Follow go behind");
    assert!(veiling(&mut window).is_none());
}

/// Сколько клипов плеер рисует в своём монтаже.
fn drawn(window: &mut Window) -> Vec<u64> {
    let state = window.app().fake_playback().state();
    let tracks = state.timeline.visual_tracks.iter();
    let clips = tracks.flat_map(|track| &track.clips);
    clips.map(|clip| clip.id).collect()
}

#[test]
fn a_title_does_not_cover_the_surface_it_is_about_to_lie_on() {
    let (mut window, title) = ready();
    window.settle();
    assert!(drawn(&mut window).contains(&title.value()));
    let before = window.app().document().clone();
    choose(&mut window, NOTHING, "Track an object…");
    window.settle();
    let left = drawn(&mut window);
    assert!(!left.contains(&title.value()), "мешал бы выбирать");
    assert!(!left.is_empty(), "а видео под ним на месте");
    assert_eq!(*window.app().document(), before, "сам документ не тронут");
    // Передумали: титр вернулся.
    window.press(Modifiers::NONE, Key::Escape);
    window.settle();
    assert!(drawn(&mut window).contains(&title.value()));

    choose(&mut window, NOTHING, "Track an object…");
    wait(&mut window);
    let middle = middle(&window);
    click(&mut window, middle);
    window.settle();
    assert!(
        !drawn(&mut window).contains(&title.value()),
        "ещё не лёг: на старом месте он мелькнул бы зря"
    );
    finish(&mut window);
    window.settle();
    assert!(drawn(&mut window).contains(&title.value()), "лёг и виден");
}

/// Пока титр ищет свою поверхность, его самого не видно, и ручки тоже не висят.
#[test]
fn the_handles_of_a_hidden_title_are_hidden_while_the_search_runs() {
    let (mut window, _) = ready();
    window.settle();
    assert!(handles(&window) > 0, "у выделенного титра есть ручки");
    choose(&mut window, NOTHING, "Track an object…");
    wait(&mut window);
    let middle = middle(&window);
    click(&mut window, middle);
    window.settle();
    assert_eq!(handles(&window), 0, "идёт поиск, титра не видно");
    finish(&mut window);
    window.settle();
    assert!(handles(&window) > 0, "лёг, виден и снова берётся рукой");
}

/// Белые квадраты ручек масштаба на картинке.
fn handles(window: &Window) -> usize {
    let fill = window.harness.state().config.theme.overlay_text;
    let shapes = window.harness.output().shapes.iter();
    let is_handle = |shape: &egui::Shape| {
        matches!(shape, egui::Shape::Rect(rect)
            if rect.fill == fill && rect.rect.size() == egui::Vec2::splat(12.0))
    };
    shapes.filter(|clipped| is_handle(&clipped.shape)).count()
}

#[test]
fn a_title_can_match_the_footage_without_going_behind() {
    let (mut window, title) = ready();
    choose(&mut window, NOTHING, "Track an object…");
    wait(&mut window);
    let middle = middle(&window);
    click(&mut window, middle);
    finish(&mut window);
    // Что велено клипу на экране: `(прятаться, перенимать съёмку)`.
    let told = |window: &mut Window| {
        let state = window.app().fake_playback().state();
        let tracks = state.timeline.visual_tracks.iter();
        let mut clips = tracks.flat_map(|track| &track.clips);
        let clip = clips.find(|clip| clip.id == title.value()).unwrap();
        let style = clip.style.visual_at(clip.range.start.into());
        style.veil.map(|sight| (sight.hides, sight.settles))
    };
    assert_eq!(told(&mut window), None);
    window.click("Follow match footage");
    window.settle();
    assert_eq!(told(&mut window), Some((false, true)));
    let veil = veiling(&mut window).expect("накидку готовят");
    assert!(is_shown(&window, "Studying the surface… 0%"));
    window.click("Follow go behind");
    window.settle();
    assert_eq!(told(&mut window), Some((true, true)));
    // Обоим нужен один и тот же счёт.
    assert_eq!(veiling(&mut window), Some(veil));
    window.click("Follow match footage");
    window.settle();
    assert_eq!(told(&mut window), Some((true, false)));
}
