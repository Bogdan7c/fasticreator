//! Проигрыватель целиком: команды → потоки → кадры, готовые к показу.
use super::*;
use crate::{test_support::*, timeline::*};

fn player(timeline: Timeline) -> Player {
    Player::new(gpu(), Arc::new(timeline), CANVAS, Arc::new(|| {})).unwrap()
}

fn counter_timeline() -> Timeline {
    let mut long = clip(
        1,
        VisualContent::Media(segment(counter(), 0.0)),
        VisualStyle::default(),
    );
    long.range = range(0.0, 6.0);
    timeline(vec![vec![long]])
}

/// Опрашивает проигрыватель, как это делает окно, пока условие не выполнится.
#[track_caller]
fn wait_for<T>(player: &Player, mut done: impl FnMut(&PlayerStatus) -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let status = player.poll();
        if let Some(result) = done(&status) {
            return result;
        }
        assert!(
            Instant::now() < deadline,
            "не дождались, последнее: {status:?}"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn frame_number(frame: &RenderedFrame) -> i64 {
    (frame.at.as_secs_f64() * 30.0).round() as i64
}

#[track_caller]
fn assert_shows(frame: &RenderedFrame, index: i64) {
    assert_eq!(frame.issues, vec![]);
    let actual = f64::from(read_pixels(frame).at(0.5, 0.5)[0]);
    let expected = counter_gray(index as u32);
    assert!(
        (actual - expected).abs() < 5.0,
        "кадр {index}: {actual} вместо {expected}"
    );
}

#[test]
fn seek_on_pause_shows_the_exact_frame() {
    let player = player(counter_timeline());
    for index in [0, 100, 99, 98, 97, 150] {
        let at = seconds((index as f64 + 0.5) / 30.0);
        player.seek(at);
        let frame = wait_for(&player, |status| {
            status.frame.clone().filter(|frame| frame.at == at)
        });
        assert_shows(&frame, index);
        assert_eq!(player.poll().phase, PlaybackPhase::Paused);
    }
}

#[test]
fn opening_another_project_never_shows_the_previous_one() {
    let player = player(counter_timeline());
    player.seek(seconds(4.0));
    player.play(1.0);
    wait_for(&player, |status| {
        status
            .frame
            .as_ref()
            .filter(|frame| frame.at > seconds(4.1))?;
        Some(())
    });
    let mut other = clip(
        1,
        VisualContent::Media(segment(quadrants(), 0.0)),
        VisualStyle::default(),
    );
    other.range = range(0.0, 1.0);
    player.open(Arc::new(timeline(vec![vec![other]])), CANVAS);
    let first = wait_for(&player, |status| status.frame.clone());
    assert_eq!(
        first.at,
        MediaTime::ZERO,
        "новый проект открывается с начала"
    );
    // Красная четверть: у счётчика все кадры серые.
    assert_color(read_pixels(&first).at(0.25, 0.25), [255, 0, 0]);
    let status = player.poll();
    assert_eq!(status.phase, PlaybackPhase::Paused);
    assert_eq!(status.position, MediaTime::ZERO);
}

#[test]
fn playback_shows_frames_in_order_on_time_and_stops_at_the_end() {
    let player = player(counter_timeline());
    player.seek(seconds(4.0));
    player.play(1.0);
    let started = wait_for(&player, |status| {
        (status.phase == PlaybackPhase::Playing).then(Instant::now)
    });
    let mut seen = Vec::new();
    // Неудачи смотрят у каждого кадра: кадр номер 150 на занятой машине могут и не застать, и тогда о картинке не спросил бы никто.
    let mut issues = Vec::new();
    wait_for(&player, |status| {
        if let Some(frame) = &status.frame {
            let late = status.position.as_secs_f64() - frame.at.as_secs_f64();
            seen.push((frame_number(frame), late));
            issues.extend(frame.issues.iter().cloned());
            if frame_number(frame) == 150 {
                assert_shows(frame, 150);
            }
        }
        (status.phase == PlaybackPhase::Ended).then_some(())
    });
    assert_eq!(issues, vec![], "кадры из файла не показаны");
    let took = started.elapsed().as_secs_f64();
    assert!((1.8..2.6).contains(&took), "две секунды монтажа шли {took}");
    let playing: Vec<_> = seen.iter().filter(|(index, _)| *index < 179).collect();
    assert!(
        playing.len() > 50,
        "показано всего {} кадров из 60",
        playing.len()
    );
    assert!(
        playing.windows(2).all(|pair| pair[0].0 < pair[1].0),
        "порядок нарушен: {seen:?}"
    );
    let last = wait_for(&player, |_| Some(player.shared.lock().still_position()));
    assert_eq!(last, seconds(6.0));
}

#[test]
fn edits_and_seeks_during_playback_do_not_stop_it() {
    let player = player(counter_timeline());
    player.play(1.0);
    wait_for(&player, |status| {
        (status.phase == PlaybackPhase::Playing).then_some(())
    });
    player.set_content(Arc::new(counter_timeline()), CANVAS);
    assert_eq!(player.poll().phase, PlaybackPhase::Playing);
    player.seek(seconds(3.0));
    let frame = wait_for(&player, |status| {
        let after_seek = status.position >= seconds(3.0);
        status
            .frame
            .clone()
            .filter(|_| after_seek && status.phase == PlaybackPhase::Playing)
    });
    assert!(frame_number(&frame) >= 90, "{}", frame_number(&frame));
    player.pause();
    let paused = player.poll();
    std::thread::sleep(Duration::from_millis(60));
    assert_eq!(player.poll().position, paused.position);
    // Пауза встаёт ровно на границу кадра.
    let frames = paused.position.as_secs_f64() * 30.0;
    assert!((frames - frames.round()).abs() < 1e-6, "{frames}");
}

#[test]
fn shuttle_runs_backwards_and_fast() {
    let player = player(counter_timeline());
    player.seek(seconds(3.0));
    player.play(-1.0);
    let mut numbers = Vec::new();
    // Часы идут по стенному времени, а опоздавшие кадры пропускаются: сколько их успеет за отрезок монтажа, зависит от
    // занятости машины. Поэтому ждут самих кадров (и что отмотка ушла назад), а в запасе у неё все три секунды до нуля.
    wait_for(&player, |status| {
        if status.phase == PlaybackPhase::Playing {
            numbers.extend(status.frame.as_ref().map(frame_number));
        }
        let has_enough = numbers.len() > 3 && status.position < seconds(2.5);
        // Дошли до начала: больше кадров не будет, и проверка ниже скажет, сколько их было.
        (has_enough || status.position == MediaTime::ZERO).then_some(())
    });
    assert!(
        numbers.len() > 3 && numbers.windows(2).all(|pair| pair[0] > pair[1]),
        "{numbers:?}"
    );
    player.play(4.0);
    let begun = Instant::now();
    wait_for(&player, |status| {
        (status.phase == PlaybackPhase::Ended).then_some(())
    });
    assert!(begun.elapsed() < Duration::from_secs(3));
}

#[test]
fn empty_timeline_is_black_and_play_does_nothing() {
    let mut empty = timeline(Vec::new());
    empty.duration = MediaTime::ZERO;
    let player = player(empty);
    let frame = wait_for(&player, |status| status.frame.clone());
    assert!(read_pixels(&frame).brightest() == 0);
    player.play(1.0);
    assert_eq!(player.poll().phase, PlaybackPhase::Paused);
}

/// Один звук без картинки: играет, экран чёрный, индикатор громкости живой.
/// Видео без звука проверяют остальные тесты: у `counter` звуковой дорожки нет.
#[test]
fn sound_without_video_plays_over_black() {
    let tone = media(
        "quiet.wav",
        "-f lavfi -i sine=frequency=300:sample_rate=44100:duration=3",
    );
    let mut only_sound = timeline(Vec::new());
    only_sound.duration = seconds(1.0);
    only_sound.audio_clips = vec![AudioClip {
        height: 0,
        id: 1,
        range: range(0.0, 1.0),
        tail: MediaTime::ZERO,
        segment: segment(tone, 0.0),
        // Почти тишина: тест не должен пищать в колонки.
        style: Arc::new(FixedStyle(VisualStyle::default(), 0.002)),
        effects: Effects::default(),
        fade_in: MediaTime::ZERO,
        fade_out: MediaTime::ZERO,
        cleaning: None,
    }];
    let player = player(only_sound);
    player.play(1.0);
    let mut loudest = 0f32;
    let mut black = 0;
    let device_error = wait_for(&player, |status| {
        loudest = loudest.max(status.levels.output[0]);
        assert_eq!(status.sound_issues, vec![]);
        if let Some(frame) = &status.frame {
            assert_eq!(read_pixels(frame).brightest(), 0);
            black += 1;
        }
        (status.phase == PlaybackPhase::Ended).then(|| status.device_error.clone())
    });
    assert!(black > 0);
    // Без звуковой карты проигрывание тоже доходит до конца, только молча.
    assert!(
        device_error.is_some() || loudest > 0.0,
        "звук не дошёл до карты"
    );
}

/// Клип без звука и видеокарты для чтения: этот файл читает процессор.
fn gray_timeline(effects: Vec<VideoEffect>) -> Arc<Timeline> {
    let source = media(
        "side-view.mkv",
        "-f lavfi -i color=0x808080:s=320x180:r=30:d=4,format=yuv420p -c:v ffv1",
    );
    let content = VisualContent::Media(segment(source, 0.0));
    let mut shown = clip(1, content, VisualStyle::default());
    shown.range = range(0.0, 4.0);
    shown.effects = effects.into();
    Arc::new(timeline(vec![vec![shown]]))
}

/// Рядом с кадром приходит он же без правки. На ходу лишние виды не рисуются.
#[test]
fn another_look_arrives_with_the_same_frame() {
    let plain = gray_timeline(Vec::new());
    let brighter = effect("correction", &[("exposure", 1.0)]);
    let player = player((*plain).clone());
    let view = |tag, pace| SideView {
        tag: ViewTag(tag),
        timeline: plain.clone(),
        pace,
    };
    let programme = Programme {
        timeline: gray_timeline(vec![brighter]),
        views: vec![view(3, ViewPace::EveryFrame), view(5, ViewPace::WhenStill)],
    };
    player.set_content(programme, CANVAS);
    player.seek(seconds(1.0));
    let tags = |frame: &RenderedFrame| -> Vec<u8> {
        let views = frame.views.iter();
        views.map(|(tag, _)| tag.0).collect()
    };
    let frame = wait_for(&player, |status| {
        let frame = status.frame.clone()?;
        (frame.at == seconds(1.0)).then_some(frame)
    });
    assert_eq!((tags(&frame), frame.issues.len()), (vec![3, 5], 0));
    let gray = |frame: &RenderedFrame| read_pixels(frame).at(0.5, 0.5)[0];
    let before = RenderedFrame {
        texture: frame.views[0].1.clone(),
        ..frame.clone()
    };
    assert!(gray(&before).abs_diff(128) <= 2, "{}", gray(&before));
    assert!(gray(&frame) > 165, "{}", gray(&frame));

    player.play(1.0);
    let moving = wait_for(&player, |status| {
        let is_playing = status.phase == PlaybackPhase::Playing;
        status.frame.clone().filter(|_| is_playing)
    });
    assert_eq!(tags(&moving), [3]);
}

/// Копия здесь нарочно другой картинки: по цвету видно, откуда взят кадр.
#[test]
fn a_light_frame_on_pause_gives_way_to_the_exact_one() {
    use crate::proxies::tests::{Folder, put_film};
    let folder = Folder::new("stills");
    let shelf = folder.shelf();
    put_film(&shelf, &counter(), &quadrants(), 0, &[0.0], None);
    let is_exact = |frame: &RenderedFrame| {
        let [red, green, _] = read_pixels(frame).at(0.25, 0.25);
        red.abs_diff(green) < 5
    };
    let look = |stills| {
        let player = player(counter_timeline());
        player.draw_from(PictureSources {
            frames: ReadyFrames::Ignored,
            proxies: Some(shelf.clone()),
            stills,
            ..PictureSources::default()
        });
        let at = seconds(1.0);
        player.seek(at);
        let light = wait_for(&player, |status| {
            status.frame.clone().filter(|frame| frame.at == at)
        });
        assert!(light.is_rough && !is_exact(&light));
        (player, light)
    };
    let patience = Duration::from_millis(60);
    let (player, _) = look(Stills::ExactAfter(patience));
    let exact = wait_for(&player, |status| status.frame.clone());
    assert!(!exact.is_rough && is_exact(&exact));
    std::thread::sleep(patience * 2);
    assert!(
        player.poll().frame.is_none(),
        "точный кадр больше не меняется"
    );
    let (player, _) = look(Stills::AsPlayed);
    std::thread::sleep(patience * 3);
    assert!(player.poll().frame.is_none(), "владелец выбрал лёгкий кадр");
}

/// Последний кадр проигрывания остаётся на экране, и второй раз его никто не просит.
#[test]
fn a_light_frame_at_the_end_of_the_montage_is_sharpened_too() {
    use crate::proxies::tests::{Folder, put_film};
    let folder = Folder::new("end");
    let shelf = folder.shelf();
    put_film(&shelf, &counter(), &quadrants(), 0, &[0.0], None);
    let player = player(counter_timeline());
    player.draw_from(PictureSources {
        frames: ReadyFrames::Ignored,
        proxies: Some(shelf),
        stills: Stills::ExactAfter(Duration::from_millis(60)),
        ..PictureSources::default()
    });
    player.seek(seconds(5.6));
    player.play(1.0);
    let mut last = None;
    wait_for(&player, |status| {
        last = status.frame.clone().or(last.take());
        (status.phase == PlaybackPhase::Ended).then_some(())
    });
    let mut last = last.unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    while last.is_rough && Instant::now() < deadline {
        last = player.poll().frame.unwrap_or(last);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(!last.is_rough, "кадр остался облегчённым");
}
