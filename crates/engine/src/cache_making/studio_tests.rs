//! Отрезок кусок за куском: один кодер и одно падение на всех. Пишет здесь процессор: видеоблок проверкам недоступен.
#![allow(clippy::unwrap_used)]
use super::*;
use crate::{
    ahead::frames::FramesShelf,
    model::{
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        physics::{Physics, PhysicsKnob, PhysicsRole},
        project::{ClipSpec, MediaPlace, NewTrackPlace, Project, Speed, TrackKind},
        time::{Time, TimeRange},
    },
    shelves::{FootageLooks, Shelves},
    solids::kept_tests::{Desk, Folder, spoil_piece},
    test_support::{DirectEdits as _, TempDir},
};
use media_engine::{
    films::FilmStyle,
    render::{FrameRenderer, RenderPace},
    test_support::{assert_color, gpu, media, read_pixels},
    time::MediaRange,
};
use std::path::Path;

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

/// Девять секунд: видео, которое меняет цвет, и буква, которая над ним падает. В имени — номер процесса: готовые куски прошлого запуска к этому монтажу не подходят.
fn fall_over_a_video(bounce: f32) -> Project {
    // Полный цвет видеоблоку не по силам, и такой файл читает процессор: проверке хватит и программной видеокарты.
    let file = media(
        "fall-over-video.mp4",
        "-f lavfi -i color=red:s=640x360:r=30:d=9,hue=h=40*t -c:v libx264 -pix_fmt yuv444p -g 30",
    );
    fall_over(&file, bounce)
}

/// У каждой проверки падение своё, с этой упругостью: полка готовых кусков у всех одна.
fn fall_over(file: &Path, bounce: f32) -> Project {
    let mut film = Project::new(Default::default());
    let streams = MediaStreams::only(MediaKind::Video);
    let source = MediaSourceSpec::new("under", streams, seconds(9.0));
    let source = source.with_path(file.to_str().unwrap());
    let source = film.add_source(source).unwrap();
    let range = TimeRange::new(Time::ZERO, seconds(9.0)).unwrap();
    let under = ClipSpec::media("under", source, range, Time::ZERO, Speed::NORMAL);
    let place = MediaPlace::NewTrack(NewTrackPlace::Bottom);
    film.insert_media(under, place).unwrap();
    let track = film.add_track(TrackKind::Text, "T");
    let letter = ClipSpec::text(&std::process::id().to_string(), "O", range);
    let letter = letter.with_physics(Physics::new(PhysicsRole::Solid));
    let letter = film.add_clip(track, letter).unwrap();
    let bouncy = [(PhysicsKnob::Bounce.id(), bounce.into())];
    film.set_physics_values(letter, &bouncy.into()).unwrap();
    film
}

/// Куски выходят по одному, и каждый показывает то же, что живой монтаж. Падение посчитано один раз: монтаж у всех кусков один и тот же.
#[test]
fn a_fall_over_a_video_is_drawn_by_one_coder() {
    let gpu = gpu();
    let montage = OpenMontage::of(
        &fall_over_a_video(80.0),
        &Shelves::of_system(FootageLooks::usual()),
    )
    .unwrap();
    let size = PixelSize {
        width: 320,
        height: 180,
    };
    let task = |part, size| {
        let look = (size, FilmStyle::default());
        FramesTask::of_part(montage.clone(), FramesShelf::Playback, part, look)
    };
    let orders = Orders::default();
    let mut studio = Some(Studio::plain(&gpu, &task(0, size), &orders).unwrap());
    for part in 0..3 {
        make(&gpu, &task(part, size), &mut studio, &orders, &mut |_| ()).unwrap();
    }
    // Кадр другого размера — другой кодер, а второго здесь не открывают.
    let larger = PixelSize {
        width: 640,
        height: 360,
    };
    let refused = make(&gpu, &task(0, larger), &mut studio, &orders, &mut |_| ());
    assert!(matches!(refused, Err(Failure::Broken(_))), "{refused:?}");

    let studio = studio.unwrap();
    assert!((0..3).all(|part| studio.is_counted(part)));
    let timeline = Arc::new(studio.montage.timeline.clone());
    studio.finish().unwrap();
    let shelf = StackShelf::open(FramesShelf::Playback.folder());
    shelf.accept_from_width(size.width);
    let mut renderer = FrameRenderer::new(gpu, RenderPace::Offline);
    for at in [0.5, 2.9, 3.1, 5.0, 6.1, 8.5] {
        let at = MediaTime::from_secs_f64(at);
        let live = read_pixels(&renderer.render(&timeline, at, size).unwrap());
        let ready = renderer.render_with_stacks(&timeline, at, size, &shelf);
        let ready = ready.unwrap();
        assert!(ready.stacked > 0, "{at:?}");
        let ready = read_pixels(&ready);
        // Посреди кадра видео, внизу лежит буква.
        for place in [(0.1, 0.1), (0.5, 0.9), (0.9, 0.5)] {
            assert_color(ready.at(place.0, place.1), live.at(place.0, place.1));
        }
    }
    for part in 0..3 {
        let print = SurveyedPart::alone(&timeline, part).whole().unwrap();
        // Полка у проверок общая, и своё за собой убирают.
        let own = FramesShelf::Playback.folder();
        std::fs::remove_dir_all(own.join(format!("{:016x}", print.number()))).unwrap();
    }
}

/// Читатели файлов у кусков общие и держат открытым тот файл, который застали. Заменили его посреди отрезка — дальше рисовать нельзя: кусок лёг бы под именем нового файла с картинкой прежнего.
#[test]
fn a_file_replaced_between_parts_needs_another_helper() {
    let (gpu, folder) = (gpu(), TempDir::new("studio-replaced"));
    let film = folder.file("film.mp4");
    let coloured = |name: &str, color: &str| {
        let recipe = format!(
            "-f lavfi -i color={color}:s=640x360:r=30:d=9 -c:v libx264 -pix_fmt yuv444p -g 30"
        );
        std::fs::copy(media(name, &recipe), &film).unwrap();
    };
    coloured("studio-red.mp4", "red");
    let montage = OpenMontage::of(
        &fall_over(&film, 70.0),
        &Shelves::of_system(FootageLooks::usual()),
    );
    let montage = montage.unwrap();
    let size = PixelSize {
        width: 320,
        height: 180,
    };
    let task = |part| {
        let look = (size, FilmStyle::default());
        FramesTask::of_part(montage.clone(), FramesShelf::Playback, part, look)
    };
    let orders = Orders::default();
    let mut studio = Some(Studio::plain(&gpu, &task(0), &orders).unwrap());
    make(&gpu, &task(0), &mut studio, &orders, &mut |_| ()).unwrap();
    let first = studio.as_ref().unwrap();
    let print = SurveyedPart::alone(&first.montage.timeline, 0)
        .whole()
        .unwrap();

    coloured("studio-blue.mp4", "blue");
    let refused = make(&gpu, &task(1), &mut studio, &orders, &mut |_| ());
    let Err(Failure::Broken(why)) = refused else {
        panic!("{refused:?}");
    };
    assert_eq!(why.name(), Some("file_changed"), "{why:?}");
    // Полка у проверок общая, и своё за собой убирают.
    let own = FramesShelf::Playback.folder();
    std::fs::remove_dir_all(own.join(format!("{:016x}", print.number()))).unwrap();
}

/// Файл с готовым падением прочёлся до середины куска, а дальше испорчен. Кусок рисуют сначала, по своему расчёту: начало прежнего падения с концом нового в одном ролике не лежат.
#[test]
fn a_fall_lost_in_the_middle_starts_the_part_again() {
    let (gpu, folder) = (gpu(), Folder::new("studio-lost"));
    let film = fall_over_a_video(60.0);
    spoil_piece(&Desk::open(&film, &folder).keep(), 1);
    let mut shelves = Shelves::of_system(FootageLooks::usual());
    shelves.physics = folder.shelf();
    let montage = OpenMontage::of(&film, &shelves).unwrap();
    let size = PixelSize {
        width: 320,
        height: 180,
    };
    let look = (size, FilmStyle::default());
    let task = FramesTask::of_part(montage, FramesShelf::Playback, 0, look);
    let orders = Orders::default();
    let mut studio = Some(Studio::plain(&gpu, &task, &orders).unwrap());
    // Полка у проверок общая, и своё за собой убирают. Но прошлый запуск мог упасть раньше, а найди помощник его ролик, он ничего бы и не рисовал.
    let clears = |studio: &Studio| {
        let part = SurveyedPart::alone(&studio.montage.timeline, 0);
        let name = format!("{:016x}", part.whole().unwrap().number());
        std::fs::remove_dir_all(FramesShelf::Playback.folder().join(name))
    };
    let _ = clears(studio.as_ref().unwrap());
    make(&gpu, &task, &mut studio, &orders, &mut |_| ()).unwrap();
    let studio = studio.unwrap();
    assert_eq!(studio.let_downs, 1, "монтаж собрали снова");
    let whole = MediaRange::new(MediaTime::ZERO, studio.montage.timeline.duration);
    assert!(!studio.montage.physics_over(whole).is_recounted());
    clears(&studio).expect("ролик готов, несмотря ни на что");
}
