//! Видео подменили другим той же длины, а посчитанное по прежнему осталось: маска едет мимо лица, и человек обязан об этом узнать.
use crate::{
    app::{
        editing_tests::{PRIMARY, Window, seconds},
        tracking_desk::tests::{answer, sightings},
    },
    editor::{DocumentOrigin, EditorCommand},
    engine::object_tracking::fake::TrackingProgress,
    model::{
        ids::{ClipId, MaskId, MediaId, ObjectId},
        mask::{MaskOwner, MaskShape, MaskTemplate},
        media::{MadeFrom, MediaKind, MediaSourceSpec, MediaStreams},
        per_row::Whereabouts,
        project::{ClipSpec, Follower, MaskEdit, Project, Speed, TrackKind, TrackingEdit},
        settings::FrameSize,
        time::{Time, TimeRange},
        tracking::{WhenHidden, scene::object_spec},
    },
    state::notice_offer::NoticeOffer,
    test_support::{DirectEdits, TempDir},
};
use document::file_stamp::ContentMark;
use egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable as _;
use std::path::{Path, PathBuf};

/// Сколько длятся оба видео.
const LENGTH: f64 = 2.0;

/// Кадры, которые рисует этот источник ffmpeg: потоки, размер и длина у всех одни.
fn film(pattern: &str) -> PathBuf {
    media_engine::test_support::media(
        "street.mkv",
        &format!("-f lavfi -i {pattern}=s=640x360:r=30:d=2 -c:v ffv1 -pix_fmt yuv420p"),
    )
}

/// Кладёт видео на место прежнего целиком: недописанного никто не застанет.
fn put(film: &Path, file: &Path) {
    let fresh = file.with_extension("fresh");
    std::fs::copy(film, &fresh).unwrap();
    std::fs::rename(&fresh, file).unwrap();
}

/// Окно, где маска клипа едет за лицом, найденным в его видео.
struct Street {
    window: Window,
    file: PathBuf,
    media: MediaId,
    clip: ClipId,
    mask: MaskId,
    object: ObjectId,
    _folder: TempDir,
}

impl Street {
    fn new() -> Self {
        let folder = TempDir::new("former-video");
        let file = folder.file("street.mkv");
        put(&film("testsrc2"), &file);
        let mut window = Window::new();
        let app = window.app();
        app.change_settings(|own| own.files_checked_milliseconds = 20);
        let mut project = Project::new(Default::default());
        let streams = MediaStreams::only(MediaKind::Video);
        let source = MediaSourceSpec::new("street.mkv", streams, seconds(LENGTH))
            .with_video_frame_size(FrameSize::new(640, 360).unwrap())
            .with_path(file.to_str().unwrap())
            .with_mark(ContentMark::at(&file));
        let media = project.add_source(source).unwrap();
        let track = project.add_track(TrackKind::Video, "V1");
        let range = TimeRange::new(Time::ZERO, seconds(LENGTH)).unwrap();
        let clip = ClipSpec::media("street", media, range, Time::ZERO, Speed::NORMAL);
        let clip = project.add_clip(track, clip).unwrap();
        app.replace_document(project, DocumentOrigin::New);
        let hide = MaskEdit::Add {
            owner: MaskOwner::Clip,
            template: MaskTemplate::centered(MaskShape::Ellipse, (640.0, 360.0)),
        };
        app.apply_command(EditorCommand::EditClipMask { clip, edit: hide });
        let own = app.document().clip(clip).unwrap();
        let mask = own.masks().masks()[0].id();
        app.apply_command(EditorCommand::EditTracking(TrackingEdit::Add {
            object: Box::new(object_spec(media)),
            attach: Some(Follower::Mask { clip, mask }),
            at: Time::ZERO,
            lay: None,
            when_hidden: WhenHidden::default(),
        }));
        let object = app.document().tracked_objects().iter().next().unwrap().id();
        let street = Self {
            window,
            file,
            media,
            clip,
            mask,
            object,
            _folder: folder,
        };
        street.watched()
    }

    /// Ждёт, пока на файл посмотрят впервые.
    fn watched(mut self) -> Self {
        let file = self.file.clone();
        self.window.wait_until("первого взгляда", |window| {
            let pages = window.app().engine_ports.pages();
            matches!(pages.whereabouts(&file), Whereabouts::At(_))
        });
        self
    }

    /// Ставит на место файла другое видео и ждёт, пока проект о нём узнает.
    fn is_replaced_by(&mut self, pattern: &str) {
        let media = self.media;
        let content = |window: &mut Window| {
            let source = window.app().document().media_source(media);
            source.unwrap().content_key()
        };
        let before = content(&mut self.window);
        put(&film(pattern), &self.file);
        self.window.wait_until("нового видео", |window| {
            content(window) != before
        });
        self.window.settle();
    }

    fn notice(&mut self) -> String {
        let notice = self.window.app().state.last_notice.clone();
        notice.unwrap_or_default()
    }
}

/// Длина и потоки прежние, на монтаже перемены не видно, а маска едет по пути из прежнего видео. Сама она остаётся на месте: может быть, она скрывает лицо.
#[test]
fn a_mask_that_follows_the_former_video_is_told_about() {
    let mut street = Street::new();
    let path = |street: &mut Street| {
        let objects = street.window.app().document().tracked_objects();
        objects.get(street.object).unwrap().path().clone()
    };
    let before = path(&mut street);
    street.is_replaced_by("smptebars");
    assert_eq!(path(&mut street), before, "путь молча не меняют");
    let clip = street.clip;
    let own = street.window.app().document().clip(clip).unwrap();
    assert!(own.mask(street.mask).unwrap().follow().is_some());
    let notice = street.notice();
    assert!(
        notice.contains("previous video") && notice.contains("Car"),
        "о маске не сказано: «{notice}»"
    );
}

/// То, что стоит рядом с этим путём: и в списке предметов, и у маски.
const MARK: &str = "Made for the previous video";

impl Street {
    fn is_marked(&mut self) -> bool {
        let clip = self.clip;
        self.window.app().state.select_clip(clip);
        self.window.settle();
        self.window
            .harness
            .query_all_by_label(MARK)
            .next()
            .is_some()
    }

    fn orders(&mut self) -> usize {
        self.window.app().fake_tracker.state().orders.len()
    }
}

/// Сообщение не гаснет, пока решать есть что, и его кнопка ищет путь заново. Нашёлся он — уходят и сообщение, и пометки.
#[test]
fn the_notice_offers_to_track_again() {
    let mut street = Street::new();
    assert!(!street.is_marked());
    street.is_replaced_by("smptebars");
    assert!(street.is_marked());
    let now = street.window.app().state.notice_offer().cloned();
    let media = street.media;
    assert_eq!(now, Some(NoticeOffer::TrackAgain(vec![media])));
    assert!(street.window.app().state.fade_notice(1.0e9).is_none());
    assert!(street.notice().contains("previous video"));

    street.window.app().take_notice_offer();
    assert_eq!(street.notice(), "");
    street.window.wait_until("поиска", |window| {
        !window.app().fake_tracker.state().orders.is_empty()
    });
    assert_eq!(street.orders(), 1);
    answer(
        &mut street.window,
        TrackingProgress {
            sightings: sightings(60),
            share: 1.0,
            outcome: Some(Ok(())),
        },
    );
    street.window.settle();
    assert!(!street.is_marked());
    let object = street.object;
    let document = street.window.app().document();
    let known = document.tracked_objects().get(object).unwrap();
    assert_eq!(document.path_made_from(known), MadeFrom::Current);
}

/// Путь годится и так: пометки уходят, путь прежний, а отмена их возвращает.
#[test]
fn a_person_says_that_it_looks_right() {
    let mut street = Street::new();
    street.is_replaced_by("smptebars");
    assert!(street.is_marked());
    // Одна такая кнопка у предмета, другая у маски, которая за ним едет: дело у них одно.
    let button = |street: &Street| {
        let mut all = street.window.harness.query_all_by_label("Looks right");
        all.next().expect("кнопка").rect().center()
    };
    let at = button(&street);
    street.window.click_at(at, PRIMARY, Modifiers::NONE);
    assert!(!street.is_marked());
    assert_eq!(street.notice(), "", "предлагать больше нечего");
    street.window.press(Modifiers::CTRL, Key::Z);
    assert!(street.is_marked());
}

/// Вернули прежнее видео — и всё снова верно само.
#[test]
fn the_former_video_put_back_is_right_again() {
    let mut street = Street::new();
    street.is_replaced_by("smptebars");
    assert!(street.is_marked());
    street.is_replaced_by("testsrc2");
    assert!(!street.is_marked());
    assert!(!street.notice().contains("previous video"));
}

/// Человек сам указал файл на новом месте. Переехал тот же — всё верно; в нём другое видео — говорят то же, что и о подменённом.
#[test]
fn another_video_chosen_by_hand_is_told_about_too() {
    let mut street = Street::new();
    let media = street.media;
    for (pattern, is_other) in [("testsrc2", false), ("smptebars", true)] {
        let moved = street.file.with_file_name(format!("{pattern}.mkv"));
        put(&film(pattern), &moved);
        let app = street.window.app();
        app.request_relink(media, &moved);
        street.window.wait_until("нового места", |window| {
            let source = window.app().document().media_source(media).unwrap();
            source.asset_path() == moved.to_str() && window.app().relinks.is_empty()
        });
        street.window.settle();
        assert_eq!(street.is_marked(), is_other, "{pattern}");
        let notice = street.notice();
        assert_eq!(notice.contains("previous video"), is_other, "{notice}");
    }
}

/// Клип помечен, даже если его не выделили, а окно экспорта называет его и ничего не запрещает.
#[test]
fn the_clip_and_the_export_window_warn_too() {
    let mut street = Street::new();
    let sign = format!("{MARK}: street");
    let has_sign = |street: &Street| {
        let mut all = street.window.harness.query_all_by_label(&sign);
        all.next().is_some()
    };
    assert!(!has_sign(&street));
    street.is_replaced_by("smptebars");
    assert!(has_sign(&street));
    let app = street.window.app();
    app.gets_ready_to_export();
    street.window.settle();
    street.window.click_control("Export");
    let warning = "Masks or tracking were made for the previous video in “street”. Check them before you export.";
    street.window.harness.get_by_label(warning);
    let folder = street.file.with_file_name("film.mp4");
    street.window.app().export_ui.set_output(&folder);
    street.window.click_control("Export video");
    street.window.wait_until("экспорта", |window| {
        !window.app().exports.queue().jobs().is_empty()
    });
}

impl Street {
    /// Просит найти путь заново и ждёт, пока его начнут искать. Ответ — номер поиска у подставного трекера.
    fn tracks_again(&mut self) -> u64 {
        self.window.app().take_notice_offer();
        self.window.wait_until("поиска", |window| {
            !window.app().fake_tracker.state().orders.is_empty()
        });
        let state = self.window.app().fake_tracker.state();
        *state.orders.keys().next().unwrap()
    }

    /// Трекер ответил на всё, а окна для этого не нужно.
    fn is_found(&mut self) {
        let mut state = self.window.app().fake_tracker.state();
        let number = *state.orders.keys().next().unwrap();
        let found = TrackingProgress {
            sightings: sightings(60),
            share: 1.0,
            outcome: Some(Ok(())),
        };
        state.progress.insert(number, found);
    }
}

/// Окно свернули, и кадров у него нет, а видео подменили ещё раз. Просили найти путь по тому, что в файле теперь, и ищут его дальше в самом новом.
#[test]
fn a_minimized_window_tracks_again_in_the_newest_video() {
    let mut street = Street::new();
    street.is_replaced_by("smptebars");
    let former = street.tracks_again();
    put(&film("rgbtestsrc"), &street.file);
    street
        .window
        .wait_while_minimized("поиска в новом видео", |app| {
            let state = app.fake_tracker.state();
            state.orders.len() == 1 && !state.orders.contains_key(&former)
        });
    street.is_found();
    let object = street.object;
    street.window.wait_while_minimized("нового пути", |app| {
        let document = app.controller.stored_document();
        let known = document.tracked_objects().get(object).unwrap();
        document.path_made_from(known) == MadeFrom::Current
    });
    street.window.settle();
    assert!(!street.is_marked());
    assert!(street.window.app().state.track_tool.searches.is_empty());
}

/// Путь поправили рукой, пока его искали заново: сделанное рукой важнее. Само окно за него больше не берётся, говорит об этом, и пометка ждёт человека.
#[test]
fn a_path_put_right_by_hand_is_not_tracked_over() {
    let mut street = Street::new();
    street.is_replaced_by("smptebars");
    street.tracks_again();
    let object = street.object;
    let path = |street: &mut Street| {
        let objects = street.window.app().document().tracked_objects();
        objects.get(object).unwrap().path().clone()
    };
    let mended = EditorCommand::EditTracking(TrackingEdit::Mend {
        object,
        path: path(&mut street),
        checked: Some(seconds(1.0)),
    });
    street.window.app().apply_command(mended);
    let own = path(&mut street);
    street.window.wait_until("конца поиска", |window| {
        window.app().state.track_tool.searches.is_empty()
    });
    assert_eq!(street.orders(), 0, "искать снова никто не просил");
    assert_eq!(path(&mut street), own);
    let notice = street.notice();
    assert!(notice.contains("changed meanwhile"), "{notice}");
    assert!(street.is_marked());
}
