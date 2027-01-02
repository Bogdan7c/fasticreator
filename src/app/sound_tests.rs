//! Сведение звука в настоящем окне: ползунок дорожки, соло, микшер и линия громкости на клипе.

use super::EditorApp;
use super::compound_tests::double_click;
use super::editing_tests::{PRIMARY, Window, seconds};
use super::random_edits_tests::drag;
use crate::editor::{CompoundEdit, EditorAction, EditorCommand};
use crate::model::ids::TrackId;
use crate::model::media::{MediaKind, MediaSourceSpec, MediaStreams};
use crate::model::project::{
    Clip, ClipContent, ClipEdge, ClipSpec, LinkPolicy, MediaPlace, NewTrackPlace, Speed, Track,
    TrackKind, TrackState, VolumeLine,
};
use crate::model::sound_care::{Ducking, LoudnessTarget, SoundRole};
use crate::model::sound_mix::{Balance, Volume};
use crate::model::time::{Time, TimeRange};
use egui::{Key, Modifiers, PointerButton, Pos2, Rect, Vec2, accesskit::Role};
use egui_kittest::kittest::Queryable as _;
use media_engine::test_support::media;
use media_engine::time::MediaTime;
use media_engine::timeline::AudioEffect;

const LINE: &str = "Clip volume line";

/// Окно повыше обычного: микшер показан целиком.
pub(super) fn window() -> Window {
    let mut window = Window::new();
    window.harness.set_size(Vec2::new(1360.0, 1100.0));
    window.settle();
    window
}

fn track(window: &Window) -> &Track {
    let tracks = window.harness.state().document().tracks();
    tracks
        .iter()
        .find(|track| track.kind() == TrackKind::Audio)
        .unwrap()
}

fn volume(window: &Window) -> f64 {
    track(window).mix().volume.db()
}

fn master(window: &Window) -> Volume {
    window
        .harness
        .state()
        .document()
        .settings()
        .audio()
        .master()
}

fn sound(window: &Window) -> &Clip {
    window.clips(TrackKind::Audio)[0]
}

fn slider(window: &Window, label: &str) -> Rect {
    let name = label.replace("{track}", track(window).name());
    window
        .harness
        .get_by_role_and_label(Role::Slider, &name)
        .rect()
}

pub(super) fn undo(window: &mut Window) {
    window.press(Modifiers::CTRL, Key::Z);
}

/// Место на линии громкости в этот момент монтажа.
pub(super) fn on_line(window: &Window, at: f64) -> Pos2 {
    let x = window.point_at(at).x;
    let pieces = window.harness.get_all_by_label(LINE);
    let piece = pieces
        .map(|node| node.rect())
        .find(|rect| rect.x_range().contains(x))
        .expect("линия идёт через весь клип");
    Pos2::new(x, piece.center().y)
}

/// Громкость точек линии с точностью до десятой децибела.
fn points(window: &Window) -> Vec<(f64, f64)> {
    let tenths = |value: f64| (value * 10.0).round() / 10.0;
    let line = sound(window).volume_line();
    let keys = line.keys().iter();
    keys.map(|key| {
        let level = Volume::from_percent(key.value).db();
        (tenths(key.at.as_secs_f64()), tenths(level))
    })
    .collect()
}

#[test]
fn the_header_fader_turns_the_track_down_in_the_engine_as_one_undo_step() {
    let mut window = window();
    let fader = slider(&window, "{track} volume");
    let grip = fader.left_center() + Vec2::new(fader.width() * 0.75, 0.0);
    drag(&mut window, grip, &[grip - Vec2::X * 20.0], Modifiers::NONE);
    let quieter = volume(&window);
    assert!((-40.0..-8.0).contains(&quieter), "{quieter}");
    let heard = window.app().fake_playback().state().timeline.audio_tracks[0].gain;
    let expected = 10f32.powf(quieter as f32 / 20.0);
    assert!((heard - expected).abs() < 1e-4, "{heard} и {expected}");
    undo(&mut window);
    assert_eq!(volume(&window), 0.0);

    // Рука вернулась туда, откуда взялась: правки нет, и отменять нечего.
    let away = grip - Vec2::X * 25.0;
    drag(&mut window, grip, &[away, grip], Modifiers::NONE);
    assert_eq!(volume(&window), 0.0);
    assert!(!window.app().controller.can_undo());
}

#[test]
fn a_click_never_moves_the_fader_and_a_double_click_resets_it() {
    let mut window = window();
    let fader = slider(&window, "{track} volume");
    let far = fader.left_center() + Vec2::X * 6.0;
    window.click_at(far, PRIMARY, Modifiers::NONE);
    assert_eq!(volume(&window), 0.0);
    let grip = fader.center();
    drag(&mut window, grip, &[grip - Vec2::X * 15.0], Modifiers::NONE);
    assert!(volume(&window) < 0.0);
    double_click(&mut window, far);
    assert_eq!(volume(&window), 0.0);
}

/// Escape посреди протяжки возвращает прежнюю громкость, и рука больше ничего не меняет.
#[test]
fn escape_lets_go_of_the_fader() {
    let mut window = window();
    let grip = slider(&window, "{track} volume").center();
    escape_midway(&mut window, grip);
}

/// То же с числом под ползунком микшера: отменённая протяжка не возвращается обычной правкой.
#[test]
fn escape_lets_go_of_the_number_in_the_mixer() {
    let mut window = window();
    window.click("Mixer");
    let fader = slider(&window, "{track} mixer volume");
    // Число стоит под ползунком, между ним и кнопками дорожки.
    let mute = format!("Mute {} in mixer", track(&window).name());
    let buttons = window.harness.get_all_by_label(&mute);
    let below = buttons.map(|node| node.rect().top()).fold(0.0, f32::max);
    let grip = Pos2::new(fader.center().x + 10.0, (fader.bottom() + below) / 2.0);
    escape_midway(&mut window, grip);
    assert!(!window.app().controller.can_undo());
}

/// Тянет от `grip` влево, бросает на полпути клавишей Escape и ведёт мышь дальше.
fn escape_midway(window: &mut Window, grip: Pos2) {
    let button = |pressed, pos| egui::Event::PointerButton {
        pos,
        button: PRIMARY,
        pressed,
        modifiers: Modifiers::NONE,
    };
    window.harness.event(egui::Event::PointerMoved(grip));
    window.harness.step();
    window.harness.event(button(true, grip));
    window.harness.step();
    let volume = |window: &Window| self::volume(window);
    for step in 1..=4 {
        let at = grip - Vec2::X * 5.0 * step as f32;
        window.harness.event(egui::Event::PointerMoved(at));
        window.harness.step();
    }
    assert!(volume(window) < 0.0);
    window.press(Modifiers::NONE, Key::Escape);
    assert_eq!(volume(window), 0.0);
    let further = grip - Vec2::X * 24.0;
    window.harness.event(egui::Event::PointerMoved(further));
    window.harness.step();
    window.harness.event(button(false, further));
    window.settle();
    assert_eq!(volume(window), 0.0);
}

/// Выбранный с клавиатуры ползунок двигают стрелками, и кадр монтажа при этом стоит.
#[test]
fn arrows_turn_the_focused_fader() {
    let mut window = window();
    let name = format!("{} volume", track(&window).name());
    let node = window.harness.get_by_role_and_label(Role::Slider, &name);
    node.focus();
    window.settle();
    let position = window.app().state.player.playhead();
    for (key, expected) in [
        (Key::ArrowDown, -1.0),
        (Key::ArrowLeft, -2.0),
        (Key::ArrowUp, -1.0),
    ] {
        window.press(Modifiers::NONE, key);
        assert_eq!(volume(&window), expected, "{key:?}");
    }
    assert_eq!(window.app().state.player.playhead(), position);
}

/// Точка у самого края клипа, там же, где ручка плавного появления: берётся точка.
#[test]
fn a_point_wins_over_the_fade_handle_under_it() {
    let mut window = window();
    let place = on_line(&window, 0.4);
    double_click(&mut window, place);
    for _ in 0..6 {
        window.settle();
    }
    // Точка и ручка появления окажутся на одном месте.
    let id = sound(&window).id();
    let fade_in = sound(&window).volume_line().keys()[0].at;
    let fades = crate::model::project::ClipFades::new(fade_in, Time::ZERO);
    let fade = EditorCommand::SetClipFades { clip: id, fades };
    window.app().controller.apply(fade).unwrap();
    window.settle();
    let point = window
        .harness
        .get_by_label("Volume point 1")
        .rect()
        .center();
    drag(
        &mut window,
        point,
        &[point + Vec2::Y * 30.0],
        Modifiers::NONE,
    );
    assert!(points(&window)[0].1 < -5.0);
    assert_eq!(sound(&window).fades(), fades);
}

#[test]
fn solo_silences_the_other_track_until_it_is_released() {
    let mut window = window();
    let document = window.app().document();
    let media = document.media_sources()[0].id();
    let range = TimeRange::new(Time::ZERO, seconds(3.0)).unwrap();
    let spec = ClipSpec::media("music", media, range, Time::ZERO, Speed::NORMAL);
    let place = MediaPlace::NewTrack(NewTrackPlace::Bottom);
    let insert = EditorCommand::InsertMedia { spec, place };
    window.app().controller.apply(insert).unwrap();
    window.settle();
    let heard = |window: &mut Window| {
        let timeline = &window.app().fake_playback().state().timeline;
        let mut tracks = timeline.audio_tracks.clone();
        tracks.retain(|track| track.gain > 0.0);
        tracks.len()
    };
    assert_eq!(heard(&mut window), 2);
    let solo = format!("Solo {}", track(&window).name());
    window.click(&solo);
    assert!(track(&window).mix().solo);
    assert_eq!(heard(&mut window), 1);
    window.click(&solo);
    assert_eq!(heard(&mut window), 2);
}

/// Дорожка, наполовину ушедшая под край панели, остаётся целой: её кнопки не сползают на соседнюю.
#[test]
fn buttons_stay_on_a_track_that_goes_under_the_edge() {
    let mut window = window();
    let name = format!("Solo {}", track(&window).name());
    // Насколько соло ниже клипа своей дорожки: клип лежит по всей её высоте.
    let offset = |window: &Window| {
        let solo = window.harness.query_by_label(&name)?;
        let clips = window.harness.get_all_by_label_contains("talk.mp4");
        let lowest = clips.map(|node| node.rect().top()).fold(0.0, f32::max);
        Some(solo.rect().center().y - lowest)
    };
    let whole = offset(&window).unwrap();
    let mut shown_times = 0;
    for height in (400..1100).step_by(8) {
        window.harness.set_size(Vec2::new(1360.0, height as f32));
        window.settle();
        if let Some(shown) = offset(&window) {
            assert!(
                (shown - whole).abs() < 0.5,
                "{height}: {shown} вместо {whole}"
            );
            shown_times += 1;
        }
    }
    assert!(shown_times > 0);
}

/// Кладёт звуковой файл на новую нижнюю дорожку. Монтаж в окне длиной 12 секунд.
pub(super) fn add_sound(window: &mut Window, path: &str) -> TrackId {
    let streams = MediaStreams::only(MediaKind::Audio);
    let spec = MediaSourceSpec::new(path, streams, seconds(12.0)).with_path(path);
    let add = EditorCommand::AddMediaSource { spec };
    window.app().controller.apply(add).unwrap();
    let media = window.app().document().media_sources().last().unwrap().id();
    let range = TimeRange::new(Time::ZERO, seconds(12.0)).unwrap();
    let (stream, speed) = (MediaKind::Audio, Speed::NORMAL);
    let spec = ClipSpec::media_stream("sound", media, stream, range, Time::ZERO, speed);
    let place = MediaPlace::NewTrack(NewTrackPlace::Bottom);
    let insert = EditorCommand::InsertMedia { spec, place };
    window.app().controller.apply(insert).unwrap();
    // Файл надо ещё услышать: это работа медиасервиса.
    for _ in 0..8 {
        window.settle();
    }
    window.app().document().tracks().last().unwrap().id()
}

/// Громкость автоматики на дорожке движка в этот момент, в децибелах.
fn automatic_db(window: &mut Window, track: TrackId, at: f64) -> f32 {
    let timeline = window.app().fake_playback().state().timeline.clone();
    let mut tracks = timeline.audio_tracks.iter();
    let track = tracks.find(|heard| heard.id == track.value()).unwrap();
    track.automation.db_at(MediaTime::from_secs_f64(at))
}

/// Весь путь мышью: программа сама поняла, где диктор, а где музыка, музыке велели уступать,
/// и движок получил кривую. Одна отмена возвращает как было.
#[test]
fn music_told_to_give_way_is_quieter_under_the_voice_in_the_engine() {
    let mut window = window();
    let voice = add_sound(&mut window, "/media/voice.wav");
    let music = add_sound(&mut window, "/media/song.mp3");
    let role = |window: &mut Window, track| window.app().sound.automation().role(track);
    assert_eq!(role(&mut window, voice), Some(SoundRole::Voice));
    assert_eq!(role(&mut window, music), Some(SoundRole::Music));
    let name = |window: &mut Window, id| {
        let document = window.app().document();
        let mut tracks = document.tracks().iter();
        tracks
            .find(|track| track.id() == id)
            .unwrap()
            .name()
            .to_owned()
    };
    let menu = format!("{} role", name(&mut window, music));
    window.click(&menu);
    window.click("Quieter under voice");
    let depths = [2.0, 6.0].map(|at| automatic_db(&mut window, music, at));
    assert_eq!(depths, [0.0, -12.0]);
    assert_eq!(automatic_db(&mut window, voice, 6.0), 0.0);

    // Диктора назвали музыкой: уступать стало некому.
    window.press(Modifiers::NONE, Key::Escape);
    let menu = format!("{} role", name(&mut window, voice));
    window.click(&menu);
    window.click("Music");
    assert_eq!(automatic_db(&mut window, music, 6.0), 0.0);
    window.press(Modifiers::NONE, Key::Escape);
    undo(&mut window);
    assert_eq!(automatic_db(&mut window, music, 6.0), -12.0);
    undo(&mut window);
    assert_eq!(automatic_db(&mut window, music, 6.0), 0.0);
}

/// Эффект на всю дорожку ставят в том же меню, и движок получает его вместе с ручкой.
#[test]
fn a_track_effect_is_added_from_the_menu_and_reaches_the_engine() {
    let mut window = window();
    let heard = |window: &mut Window| {
        let timeline = window.app().fake_playback().state().timeline.clone();
        timeline.audio_tracks[0]
            .effects
            .at(MediaTime::ZERO)
            .to_vec()
    };
    let menu = format!("{} role", track(&window).name());
    window.click(&menu);
    window.click("Add effect");
    // Меню плавно прокручивается к раскрытому списку.
    for _ in 0..4 {
        window.settle();
    }
    window.click("   High-pass filter");
    assert!(matches!(
        heard(&mut window)[..],
        [AudioEffect::HighPass { .. }]
    ));
    window.click("High-pass filter");
    assert_eq!(heard(&mut window).len(), 0, "выключен, но остался в списке");
    window.click("Remove track effect");
    assert_eq!(track(&window).effects().instances().len(), 0);
    window.press(Modifiers::NONE, Key::Escape);
    for _ in 0..2 {
        undo(&mut window);
    }
    assert_eq!(heard(&mut window).len(), 1);
}

#[test]
fn even_voice_reaches_the_engine_from_the_inspector() {
    let mut window = window();
    let track = add_sound(&mut window, "/media/voice.wav");
    let document = window.app().document();
    let mut tracks = document.tracks().iter();
    let clip = tracks.find(|other| other.id() == track).unwrap().clips()[0].id();
    window.app().state.select_clip(clip);
    window.settle();
    let gain = |window: &mut Window| {
        let timeline = window.app().fake_playback().state().timeline.clone();
        let mut clips = timeline.audio_clips.iter();
        let clip = clips.find(|heard| heard.id == clip.value()).unwrap();
        clip.style.gain_at(MediaTime::from_secs_f64(6.0))
    };
    assert_eq!(gain(&mut window), 1.0);
    let slider = window
        .harness
        .get_by_role_and_label(Role::Slider, "Even voice")
        .rect();
    let start = slider.left_center() + Vec2::X * 2.0;
    drag(
        &mut window,
        start,
        &[slider.right_center() + Vec2::X * 40.0],
        Modifiers::NONE,
    );
    // Диктор мока вместе с паузами между слогами говорит на −21 LUFS, ровный голос — на −18.
    let raised = 20.0 * gain(&mut window).log10();
    assert!((raised - 3.0).abs() < 0.2, "{raised}");
    undo(&mut window);
    assert_eq!(gain(&mut window), 1.0);
}

#[test]
fn the_mixer_opens_by_its_button_and_drives_the_master() {
    let mut window = window();
    let sliders = |window: &Window| {
        let named = window.harness.query_all_by_role(Role::Slider);
        named.count()
    };
    let hidden = sliders(&window);
    window.click("Mixer");
    assert!(
        sliders(&window) >= hidden + 3,
        "дорожка, баланс и общий выход"
    );
    assert!(window.app().workspace.memory().mixer_visible);

    let fader = slider(&window, "Master volume").center();
    drag(
        &mut window,
        fader,
        &[fader + Vec2::Y * 30.0],
        Modifiers::NONE,
    );
    let turned = master(&window);
    assert!(turned.db() < -5.0, "{turned:?}");
    let heard = window.app().fake_playback().state().timeline.master.gain;
    assert!((heard - turned.gain()).abs() < 1e-6);
    undo(&mut window);
    assert_eq!(master(&window), Volume::UNITY);

    let balance = slider(&window, "{track} balance").center();
    drag(
        &mut window,
        balance,
        &[balance - Vec2::X * 100.0],
        Modifiers::NONE,
    );
    assert_eq!(track(&window).mix().balance, Balance::from_percent(-100.0));
    double_click(&mut window, balance);
    assert_eq!(track(&window).mix().balance, Balance::CENTER);

    let mixer_volume = slider(&window, "{track} mixer volume").center();
    drag(
        &mut window,
        mixer_volume,
        &[mixer_volume - Vec2::Y * 500.0],
        Modifiers::NONE,
    );
    assert_eq!(volume(&window), Volume::LOUDEST.db(), "выше края не бывает");
    window.click("Mixer");
    assert_eq!(sliders(&window), hidden);
}

#[test]
fn the_line_on_a_clip_is_dragged_by_hand_and_heard_by_the_engine() {
    let mut window = window();
    let grip = on_line(&window, 4.0);
    drag(&mut window, grip, &[grip + Vec2::Y * 40.0], Modifiers::NONE);
    let VolumeLine::Level(level) = sound(&window).volume_line() else {
        panic!("без точек громкость одна на весь клип")
    };
    assert!((-25.0..-10.0).contains(&level.db()), "{level:?}");
    let id = sound(&window).id();
    assert!(window.app().state.is_clip_selected(id));
    assert_eq!(
        window.spans(TrackKind::Audio),
        [(0.0, 8.0)],
        "клип не сдвинулся"
    );
    let clip = window.app().fake_playback().state().timeline.audio_clips[0].clone();
    let middle = media_engine::time::MediaTime::from_secs_f64(4.0);
    let heard = clip.style.gain_at(middle);
    assert!((heard - level.gain()).abs() < 1e-3, "{heard} и {level:?}");
    undo(&mut window);
    assert_eq!(
        sound(&window).volume_line(),
        VolumeLine::Level(Volume::UNITY)
    );
}

#[test]
fn points_are_added_shaped_and_deleted_on_the_line() {
    let mut window = window();
    for at in [2.0, 6.0] {
        let place = on_line(&window, at);
        double_click(&mut window, place);
        // Иначе следующая пара щелчков сочлась бы с этой за тройной.
        for _ in 0..6 {
            window.settle();
        }
    }
    let placed = points(&window);
    assert_eq!(placed.len(), 2, "{placed:?}");
    assert!(
        placed.iter().all(|(_, level)| *level == 0.0),
        "звук прежний"
    );

    let second = window
        .harness
        .get_by_label("Volume point 2")
        .rect()
        .center();
    let lower = second + Vec2::new(0.0, 40.0);
    drag(&mut window, second, &[lower], Modifiers::NONE);
    let shaped = points(&window);
    assert_eq!(shaped[0], placed[0]);
    assert_eq!(shaped[1].0, placed[1].0, "строго вниз время не меняется");
    assert!(shaped[1].1 < -10.0);

    // Участок между точками поднимает обе; наклон при этом ловится под самой линией.
    let slope = on_line(&window, 4.0);
    drag(
        &mut window,
        slope,
        &[slope + Vec2::Y * 15.0],
        Modifiers::NONE,
    );
    let moved = points(&window);
    assert!(
        moved[0].1 < shaped[0].1 && moved[1].1 < shaped[1].1,
        "{moved:?}"
    );
    undo(&mut window);
    assert_eq!(points(&window), shaped);

    let first = window
        .harness
        .get_by_label("Volume point 1")
        .rect()
        .center();
    drag(
        &mut window,
        first,
        &[first + Vec2::X * 5000.0],
        Modifiers::NONE,
    );
    let crowded = points(&window);
    assert_eq!(
        crowded.len(),
        2,
        "точка не перескочила соседнюю: {crowded:?}"
    );
    undo(&mut window);

    let first = window
        .harness
        .get_by_label("Volume point 1")
        .rect()
        .center();
    window.click_at(first, PointerButton::Secondary, Modifiers::NONE);
    window.click("Delete volume point");
    assert_eq!(points(&window), shaped[1..]);
    let last = window
        .harness
        .get_by_label("Volume point 1")
        .rect()
        .center();
    window.click_at(last, PointerButton::Secondary, Modifiers::NONE);
    window.click("Reset volume");
    assert_eq!(
        sound(&window).volume_line(),
        VolumeLine::Level(Volume::UNITY)
    );
}

/// На запертой дорожке линию видно, но взяться за неё нельзя.
#[test]
fn a_locked_track_shows_the_line_but_keeps_it() {
    let mut window = window();
    assert!(window.harness.query_all_by_label(LINE).count() > 0);
    let id = track(&window).id();
    let state = crate::model::project::TrackState::Lock(true);
    let lock = EditorCommand::SetTrackState { track: id, state };
    window.app().controller.apply(lock).unwrap();
    window.settle();
    assert_eq!(window.harness.query_all_by_label(LINE).count(), 0);
}

/// Линия идёт через середину клипа, а за середину его и двигают: вбок уезжает клип, а его
/// громкость остаётся прежней. Щелчок и меню на линии тоже достаются клипу.
#[test]
fn the_line_does_not_get_in_the_way_of_the_clip() {
    let mut window = window();
    window.app().state.clear_selection();
    window.settle();
    let grip = on_line(&window, 4.0);
    window.click_at(grip, PRIMARY, Modifiers::NONE);
    let id = sound(&window).id();
    assert!(window.app().state.is_clip_selected(id));
    window.click_at(grip, PointerButton::Secondary, Modifiers::NONE);
    window.harness.get_by_label("Detach audio");
    window.press(Modifiers::NONE, Key::Escape);

    window.app().state.timeline.toggle_main_magnet();
    drag(
        &mut window,
        grip,
        &[grip + Vec2::new(200.0, 6.0)],
        Modifiers::NONE,
    );
    let moved = window.spans(TrackKind::Audio)[0].0;
    assert!(moved > 0.5, "{moved}");
    assert_eq!(
        sound(&window).volume_line(),
        VolumeLine::Level(Volume::UNITY)
    );
    undo(&mut window);
    window.assert_pairs(&[(0.0, 8.0)]);
}

fn start_balance(window: &mut Window) {
    window.click("Balance sound");
    window.click("Podcast");
}

fn wait_for_balance(window: &mut Window) {
    window.wait_until("расчёт кончился", |window| {
        window.app().state.balance_progress.is_none()
    });
}

/// Звук, который движок сведёт по-настоящему: мок зовёт диктором файл с «voice» в имени.
fn add_real_voice(window: &mut Window) -> TrackId {
    let voice = media(
        "window-voice.wav",
        "-f lavfi -i aevalsrc='0.02*sin(2*PI*300*t)*lt(mod(t,0.7),0.5)*lt(mod(t,8),4)':s=48000:d=12 -ac 2 -c:a pcm_f32le",
    );
    add_sound(window, voice.to_str().unwrap())
}

/// Отмена посреди расчёта его прекращает: иначе он отнял бы возможность вернуть правку.
#[test]
fn undo_during_the_balance_keeps_redo() {
    let mut window = window();
    add_real_voice(&mut window);
    start_balance(&mut window);
    undo(&mut window);
    window.settle();
    assert_eq!(window.app().state.balance_progress, None);
    assert!(window.app().controller.can_redo());
}

/// Окно свернули сразу после заказа, и кадров у него нет. Рядом тем временем положили ещё один голос, и посчитанное устарело. Баланс всё равно ложится, и он — о нынешнем звуке.
#[test]
fn a_minimized_window_still_gets_its_balance() {
    let mut window = window();
    add_real_voice(&mut window);
    let master = |app: &mut EditorApp| app.controller.stored_document().settings().audio().master();
    let before = master(window.app());
    let host = window.app().controller.host().clone();
    // Посчитанное ждёт, пока разрешат править: второй голос появится раньше, чем оно ляжет.
    host.refuse_edits(kernel::NoEdits::Ending);
    window.app().balance_sound(LoudnessTarget::Podcast);
    add_real_voice(&mut window);
    host.accept_edits(kernel::NoEdits::Ending);
    window.wait_while_minimized("баланса", |app| master(app) != before);
    let balanced = master(window.app());

    let mut afresh = self::window();
    for _ in 0..2 {
        add_real_voice(&mut afresh);
    }
    afresh.app().balance_sound(LoudnessTarget::Podcast);
    wait_for_balance(&mut afresh);
    assert_eq!(balanced, master(afresh.app()), "выровняли прежний звук");
    // Окно развернули: человеку сказано, что вышло, и ждать больше нечего.
    wait_for_balance(&mut window);
    let said = window.app().state.last_notice.clone().unwrap();
    assert!(said.starts_with("Sound balanced at -1"), "{said}");
}

/// Пока считали баланс, дорожку подвинули рукой. Громкость остаётся такой, общий выход прежний, и человеку сказано почему.
#[test]
fn a_track_moved_by_hand_meanwhile_is_left_alone() {
    let mut window = window();
    let voice = add_real_voice(&mut window);
    let host = window.app().controller.host().clone();
    host.refuse_edits(kernel::NoEdits::Ending);
    window.app().balance_sound(LoudnessTarget::Podcast);
    let by_hand = Volume::from_db(-9.0);
    window.app().apply_command(EditorCommand::SetTrackState {
        track: voice,
        state: TrackState::Volume(by_hand),
    });
    let before = window.app().controller.stored_document().clone();
    host.accept_edits(kernel::NoEdits::Ending);
    wait_for_balance(&mut window);
    let document = window.app().controller.stored_document();
    assert_eq!(document.track(voice).unwrap().mix().volume, by_hand);
    assert_eq!(document.settings().audio(), before.settings().audio());
    let said = window.app().state.last_notice.clone().unwrap();
    assert!(said.contains("volume of a track was set"), "{said}");
}

/// Пока считали баланс, общий выход поставили рукой. Это решили позже, и посчитанное его не трогает, а человеку сказано почему.
#[test]
fn an_output_set_by_hand_meanwhile_is_left_alone() {
    let mut window = window();
    add_real_voice(&mut window);
    let host = window.app().controller.host().clone();
    // Посчитанное ждёт, пока разрешат править: выход поставят раньше, чем оно ляжет.
    host.refuse_edits(kernel::NoEdits::Ending);
    window.app().balance_sound(LoudnessTarget::Podcast);
    let by_hand = Volume::from_db(-7.0);
    let before = window.app().document().project_settings();
    let edits = before
        .with_audio(before.audio().with_master(by_hand))
        .edits_since(before);
    window
        .app()
        .apply_command(EditorCommand::EditProjectSettings { edits });
    host.accept_edits(kernel::NoEdits::Ending);
    wait_for_balance(&mut window);
    let document = window.app().controller.stored_document();
    assert_eq!(document.settings().audio().master(), by_hand);
    let said = window.app().state.last_notice.clone().unwrap();
    assert!(said.contains("output volume was set meanwhile"), "{said}");
}

/// Окно потеряло фокус посреди перетаскивания, и кадров у него больше нет: отпускания кнопки никто не увидит. Перетаскивание кончают без кадра, и посчитанное ложится.
#[test]
fn a_drag_the_window_lost_does_not_hold_the_balance_back() {
    let mut window = window();
    let voice = add_real_voice(&mut window);
    let master = |app: &mut EditorApp| app.controller.stored_document().settings().audio().master();
    let before = master(window.app());
    let host = window.app().controller.host().clone();
    // Посчитанное ждёт, пока разрешат править: рука возьмётся за край голоса раньше, чем оно ляжет.
    host.refuse_edits(kernel::NoEdits::Ending);
    window.app().balance_sound(LoudnessTarget::Podcast);
    let clip = window.app().document().track(voice).unwrap().clips()[0].id();
    let (edge, at) = (ClipEdge::End, seconds(9.0));
    let command = EditorCommand::TrimClip { clip, edge, at };
    let drag = vec![EditorAction::BeginGesture, EditorAction::Preview(command)];
    window.app().apply_actions(drag);
    host.accept_edits(kernel::NoEdits::Ending);
    window.app().finish_abandoned_drag();
    assert!(!window.app().controller.gesture_active());
    window.wait_while_minimized("баланса", |app| master(app) != before);
}

/// Во время расчёта заглянули в составной клип: баланс ложится на весь монтаж, а человек остаётся там, где был.
#[test]
fn balance_is_ready_even_inside_a_compound() {
    let mut window = window();
    let track = add_real_voice(&mut window);
    let document = window.app().document();
    let mut tracks = document.tracks().iter();
    let clip = tracks.find(|known| known.id() == track).unwrap().clips()[0].id();
    let (clips, links) = (vec![clip], LinkPolicy::PreserveLinks);
    let fold = EditorCommand::Compound(CompoundEdit::Fold {
        clips,
        links,
        center: None,
    });
    window.app().controller.apply(fold).unwrap();
    window.settle();
    let document = window.app().document();
    let mut clips = document.tracks().iter().flat_map(|track| track.clips());
    let compound = clips.find(|clip| matches!(clip.content(), ClipContent::Compound(_)));
    let compound = compound.unwrap().id();
    start_balance(&mut window);
    window.app().open_compound_clip(compound);
    let before = window.app().document().settings().audio().master();
    wait_for_balance(&mut window);
    let said = window.app().state.last_notice.clone().unwrap();
    assert!(said.starts_with("Sound balanced at -1"), "{said}");
    let document = window.app().document();
    assert_ne!(
        document.open_sequence(),
        crate::model::project::SequenceId::Root
    );
    assert_ne!(document.settings().audio().master(), before);
}

/// Escape посреди протяжки числа в меню возвращает прежнее значение и не закрывает меню.
#[test]
fn escape_lets_go_of_the_number_inside_a_menu() {
    let mut window = window();
    let id = track(&window).id();
    let state = TrackState::Ducking(Ducking::USUAL);
    let give_way = EditorCommand::SetTrackState { track: id, state };
    window.app().controller.apply(give_way).unwrap();
    window.settle();
    let menu = format!("{} role", track(&window).name());
    window.click(&menu);
    let field = window.harness.get_by_label("Quieter by, in dB: 12 dB");
    let grip = field.rect().center();
    let depth = |window: &Window| track(window).mix().ducking;
    let moves = |window: &mut Window, at| {
        window.harness.event(egui::Event::PointerMoved(at));
        window.harness.step();
    };
    let button = |pressed, pos| egui::Event::PointerButton {
        pos,
        button: PRIMARY,
        pressed,
        modifiers: Modifiers::NONE,
    };
    moves(&mut window, grip);
    window.harness.event(button(true, grip));
    for step in 1..=4 {
        moves(&mut window, grip + Vec2::X * 6.0 * step as f32);
    }
    assert_ne!(depth(&window), Ducking::USUAL);
    window.press(Modifiers::NONE, Key::Escape);
    assert_eq!(depth(&window), Ducking::USUAL);
    window.harness.event(button(false, grip));
    window.settle();
    assert_eq!(depth(&window), Ducking::USUAL);
    assert!(
        window
            .harness
            .query_by_label("Quieter under voice")
            .is_some()
    );
}

/// Весь путь кнопки: меню, расчёт в своём потоке, одна правка, движок и одна отмена.
#[test]
fn balance_button_sets_the_whole_mix_as_one_undo_step() {
    let mut window = window();
    add_real_voice(&mut window);
    let before = window.app().document().clone();
    start_balance(&mut window);
    wait_for_balance(&mut window);
    let said = window.app().state.last_notice.clone().unwrap();
    assert!(said.starts_with("Sound balanced at -1"), "{said}");
    let audio = window.app().document().settings().audio();
    let heard = window.app().fake_playback().state().timeline.master;
    assert_eq!(heard.gain, audio.master().gain());
    assert_eq!(heard.ceiling, Volume::from_db(-1.0).gain());
    undo(&mut window);
    assert!(*window.app().document() == before);
}

#[test]
fn peak_limit_leaves_a_margin_by_a_click() {
    let mut window = window();
    window.click("Mixer");
    let ceiling = |window: &mut Window| window.app().document().settings().audio().ceiling().db();
    window.click("Peak limit");
    assert_eq!(ceiling(&mut window), -1.0);
    window.click("Peak limit");
    assert_eq!(ceiling(&mut window), 0.0);
}
