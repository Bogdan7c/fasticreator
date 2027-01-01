//! Субтитры из речи: от кнопки до готового кадра, файла и общего вида.
use super::*;
use crate::app::picker::FilePicker;
use crate::engine::shelves::Shelves;
use crate::session::works::{FileSeen, fake::FileAnswer};
use crate::test_support::TempDir;
use crate::{
    app::{
        editing_tests::{Window, seconds},
        transcript_tests::{say, window},
    },
    engine::{automation::SoundAutomation, build_timeline, plan::PlaybackPlan},
    model::{
        clip_style::StyleEdit,
        keyframe::StyleParameter,
        project::{ClipContent, TrackKind},
        settings::FrameSize,
        text::{TextColor, TextEdit, TextInk, TextLayer, TextRange},
        time::Time,
    },
};
use egui_kittest::kittest::Queryable as _;
use media_engine::{
    render::{FrameRenderer, RenderPace},
    test_support::{gpu, read_pixels},
    timeline::PixelSize,
    transcript::SpeechProgress,
};
use model_store::Presence;
use std::{
    collections::{HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

/// Окно, где речь уже услышана: две фразы на первой и на пятой секунде.
fn heard() -> Window {
    let (mut window, speech, _) = window(Presence::Ready);
    window.click("Transcribe");
    say(&speech, &[("раз два три четыре", 1.0), ("пять шесть", 5.0)]);
    speech.state().progress = Some(SpeechProgress::Ready);
    window.settle();
    window
}

fn create(window: &mut Window, length: &str) {
    let again = window.app().document().captions().next().is_some();
    window.click(if again {
        "Recreate captions"
    } else {
        "Create captions"
    });
    window.harness.get_by_label_contains(length).click();
    window.settle();
}

fn texts(window: &Window) -> Vec<(String, f64, f64)> {
    let clips = window.clips(TrackKind::Text).into_iter();
    let round = |at: Time| (at.as_secs_f64() * 100.0).round() / 100.0;
    clips
        .map(|clip| {
            let ClipContent::Text { text } = clip.content() else {
                panic!("на дорожке текста не текст");
            };
            (text.clone(), round(clip.start()), round(clip.end()))
        })
        .collect()
}

fn colors(window: &Window) -> Vec<TextColor> {
    let clips = window.clips(TrackKind::Text).into_iter();
    clips
        .map(|clip| clip.text_presentation().unwrap().style().look.color)
        .collect()
}

#[test]
fn speech_becomes_captions_and_one_undo_removes_them() {
    let mut window = heard();
    create(&mut window, "Full phrases");
    let phrases = [
        ("раз два три четыре".to_owned(), 1.0, 3.3),
        ("пять шесть".to_owned(), 5.0, 7.3),
    ];
    assert_eq!(texts(&window), phrases);
    // Другая длина заменяет прежние субтитры, а не ложится рядом.
    create(&mut window, "A few words");
    let words = texts(&window);
    assert!(words.len() >= 3, "{words:?}");
    let look = |window: &Window| {
        let clips = window.clips(TrackKind::Text);
        let style = clips[0].text_presentation().unwrap().style().clone();
        style.look.is_on(TextLayer::Spoken)
    };
    assert!(look(&window), "звучащее слово выделено");
    window.press(egui::Modifiers::CTRL, egui::Key::Z);
    assert_eq!(texts(&window), phrases);
    assert!(!look(&window));
    window.press(egui::Modifiers::CTRL, egui::Key::Z);
    assert!(texts(&window).is_empty());
}

/// Середина выделенного слова в готовом кадре монтажа, в долях ширины. `None` — не выделено.
fn painted_word(window: &mut Window, at: f64) -> Option<f64> {
    const FRAME: PixelSize = PixelSize {
        width: 960,
        height: 540,
    };
    let plan = PlaybackPlan::snapshot(window.app().document()).unwrap();
    let shelf = Shelves::within("unused");
    // Самого видео на диске нет: остаются только субтитры.
    let media = plan
        .sources()
        .iter()
        .map(|source| source.resolved().media());
    let offline: HashSet<_> = media.collect();
    let timeline = build_timeline(
        &plan,
        &offline,
        &SoundAutomation::default(),
        &shelf,
        &Default::default(),
    );
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let at = crate::engine::to_media_time(seconds(at));
    let frame = renderer.render(&timeline, at, FRAME).unwrap();
    let pixels = read_pixels(&frame);
    let yellow = |[red, green, blue]: [u8; 3]| red > 200 && green > 160 && blue < 90;
    let (mut sum, mut count) = (0.0, 0.0);
    for y in 0..FRAME.height {
        for x in 0..FRAME.width {
            let across = (f64::from(x) + 0.5) / f64::from(FRAME.width);
            let down = (f64::from(y) + 0.5) / f64::from(FRAME.height);
            if yellow(pixels.at(across, down)) {
                (sum, count) = (sum + across, count + 1.0);
            }
        }
    }
    (count > 0.0).then_some(sum / count)
}

/// То же, что увидит зритель готового файла: просмотр и экспорт рисуют кадр одним и тем же.
#[test]
fn the_word_that_sounds_is_painted_in_the_finished_frame() {
    let mut window = heard();
    create(&mut window, "A few words");
    // «пять шесть» стоит посередине: первое слово слева от середины, второе справа.
    let first = painted_word(&mut window, 5.5).unwrap();
    let second = painted_word(&mut window, 6.5).unwrap();
    assert!((0.3..0.48).contains(&first), "{first}");
    assert!((0.52..0.7).contains(&second), "{second}");
    assert_eq!(painted_word(&mut window, 4.5), None);
}

#[test]
fn a_look_changed_on_one_caption_reaches_all_of_them() {
    let mut window = heard();
    create(&mut window, "Full phrases");
    let clip = window.clips(TrackKind::Text)[0].id();
    let paint = |color| {
        vec![EditorAction::Command(EditorCommand::EditClipText {
            clip,
            edit: TextEdit::Ink {
                ink: TextInk::Fill,
                color,
            },
        })]
    };
    window.app().apply_actions(paint(TextColor::BLACK));
    assert_eq!(colors(&window), [TextColor::BLACK; 2]);

    // Место на кадре тоже общее.
    let fade = EditorCommand::EditClipStyle {
        clip,
        edits: vec![StyleEdit::Number(StyleParameter::Opacity, 0.5)],
    };
    window
        .app()
        .apply_actions(vec![EditorAction::Command(fade)]);
    let faded = |window: &Window| {
        let clips = window.clips(TrackKind::Text).into_iter();
        clips.filter(|clip| clip.style().opacity == 0.5).count()
    };
    assert_eq!(faded(&window), 2);

    // Пересозданные субтитры сохраняют вид.
    create(&mut window, "Full phrases");
    assert_eq!(colors(&window), [TextColor::BLACK; 2]);
    assert_eq!(faded(&window), 2);

    let clip = window.clips(TrackKind::Text)[0].id();
    window.app().state.select_clip(clip);
    window.settle();
    window.click("This one");
    window
        .app()
        .apply_actions(vec![EditorAction::Command(EditorCommand::EditClipText {
            clip,
            edit: TextEdit::Ink {
                ink: TextInk::Fill,
                color: TextColor::WHITE,
            },
        })]);
    assert_eq!(colors(&window), [TextColor::WHITE, TextColor::BLACK]);
}

#[test]
fn a_corrected_letter_stays_in_its_own_caption() {
    let mut window = heard();
    create(&mut window, "Full phrases");
    let clip = window.clips(TrackKind::Text)[1].id();
    let range: TextRange = 0.."пять".len();
    let with = "Семь".to_owned();
    window
        .app()
        .apply_actions(vec![EditorAction::Command(EditorCommand::EditClipText {
            clip,
            edit: TextEdit::Replace { range, with },
        })]);
    let texts = texts(&window);
    assert_eq!(texts[0].0, "раз два три четыре");
    assert_eq!(texts[1].0, "Семь шесть");
}

#[test]
fn subtitles_are_saved_as_the_viewer_sees_them() {
    let mut window = heard();
    create(&mut window, "Full phrases");
    let folder = TempDir::new("captions");
    save_as(&mut window, vec![folder.path().join("фильм")]);
    let saved = std::fs::read_to_string(folder.path().join("фильм.srt")).unwrap();
    let expected = "1\n00:00:01,000 --> 00:00:03,300\nраз два три четыре\n\n\
                    2\n00:00:05,000 --> 00:00:07,300\nпять шесть\n\n";
    assert_eq!(saved, expected);
    let missing = folder.path().join("нет такой папки").join("фильм.srt");
    save_as(&mut window, vec![missing]);
    let message = window.app().state.last_notice.clone().unwrap_or_default();
    assert!(message.contains("not saved"), "{message}");
}

/// Окно свернули сразу после того, как назвали файл, и кадров у него нет. Субтитр поправили раньше, чем до записи дошла очередь. В файле всё равно лежат нынешние слова, и
/// согласие заменить прежний файл пережило повтор.
#[test]
fn a_minimized_window_still_saves_the_subtitles_of_now() {
    for is_replacing in [false, true] {
        let mut window = heard();
        create(&mut window, "Full phrases");
        let folder = TempDir::new("captions-minimized");
        let file = folder.path().join("фильм.srt");
        let agreed = is_replacing.then(|| {
            std::fs::write(&file, "прежние").unwrap();
            FileSeen::agreed_by_person(&file).unwrap()
        });
        // Все руки заняты файлами, которых не дочитать, пока не разрешат.
        window.app().fake_files.answer(FileAnswer::Silent);
        let silent = (0..32).map(|number| PathBuf::from(format!("/files/{number}.mp4")));
        window.app().import_files(&silent.collect::<Vec<_>>());
        window.settle();
        window.app().save_subtitles(&file, agreed);
        let clip = window.clips(TrackKind::Text)[1].id();
        let (range, with) = (0.."пять".len(), "Семь".to_owned());
        let edit = TextEdit::Replace { range, with };
        let command = EditorCommand::EditClipText { clip, edit };
        window.app().controller.apply(command).unwrap();
        window.app().fake_files.answer(FileAnswer::Read);
        let saved = || std::fs::read_to_string(&file).unwrap_or_default();
        window.wait_while_minimized("субтитров", |_| saved().contains("раз два"));
        assert!(saved().contains("Семь шесть"), "{}", saved());
        window.wait_until("окно об этом сказало", |window| {
            let notice = window.app().state.last_notice.clone();
            notice.is_some_and(|notice| notice.contains("Subtitles saved"))
        });
    }
}

/// Файл заменён, а диск не подтвердил, что новый переживёт обрыв питания. Человек узнаёт и то, что файл на месте, и это.
#[cfg(unix)]
#[test]
fn doubts_of_the_disk_about_saved_subtitles_are_told() {
    use std::os::unix::fs::PermissionsExt as _;
    let mut window = heard();
    create(&mut window, "Full phrases");
    let folder = TempDir::new("captions-doubt");
    let file = folder.path().join("фильм.srt");
    std::fs::write(&file, "прежние").unwrap();
    let shut = |mode| {
        let shut = std::fs::Permissions::from_mode(mode);
        std::fs::set_permissions(folder.path(), shut).unwrap();
    };
    // Писать в папку можно, а открыть её саму, чтобы дождаться записи, — нет.
    shut(0o300);
    if std::fs::File::open(folder.path()).is_ok() {
        // Администратору открыто всё.
        return shut(0o700);
    }
    save_as(&mut window, vec![file.clone()]);
    shut(0o700);
    assert!(std::fs::read_to_string(&file).unwrap().contains("раз два"));
    let notice = window.app().state.last_notice.clone().unwrap_or_default();
    assert!(
        notice.contains("Subtitles saved") && notice.contains("did not confirm"),
        "{notice}"
    );
}

/// Системное окно, в котором человек раз за разом набирает одно из заготовленных имён. Помнит, что ему предлагали.
struct TypedNames {
    names: Mutex<VecDeque<PathBuf>>,
    suggested: Arc<Mutex<Vec<PathBuf>>>,
}

impl FilePicker for TypedNames {
    fn pick_project_to_open(&self) -> Option<PathBuf> {
        None
    }
    fn pick_project_to_save(&self, _: &Path) -> Option<PathBuf> {
        None
    }
    fn pick_media_files(&self) -> Vec<PathBuf> {
        Vec::new()
    }
    fn pick_lut_file(&self) -> Option<PathBuf> {
        None
    }
    fn pick_font_file(&self) -> Option<PathBuf> {
        None
    }
    fn pick_video_to_save(&self, _: &Path) -> Option<PathBuf> {
        None
    }
    fn pick_subtitles_to_save(&self, suggested: &Path) -> Option<PathBuf> {
        self.suggested.lock().unwrap().push(suggested.to_owned());
        self.names.lock().unwrap().pop_front()
    }
}

/// Набирает эти имена одно за другим и ждёт, чем кончится запись. Ответ — что предлагало окно.
fn save_as(window: &mut Window, typed: Vec<PathBuf>) -> Vec<PathBuf> {
    let suggested = Arc::new(Mutex::new(Vec::new()));
    let picker = TypedNames {
        names: Mutex::new(typed.into()),
        suggested: Arc::clone(&suggested),
    };
    window.app().save.use_picker(Box::new(picker));
    window.app().ask_where_to_save_subtitles();
    // После отказа человека спрашивают снова, и диалог открывается не в тот же миг.
    window.wait_until("субтитры записаны или нет", |window| {
        let app = window.app();
        app.asked_works.is_empty() && !app.save.dialog_open()
    });
    let suggested = suggested.lock().unwrap();
    suggested.clone()
}

/// Имя набрали без расширения, а такой `.srt` уже есть: диалог спрашивал о другом имени. Файл не тронут, и человека
/// спрашивают снова — полным именем; выбрал его же — значит, заменить согласен.
#[test]
fn a_completed_name_never_replaces_subtitles_that_were_there() {
    for confirms in [false, true] {
        let mut window = heard();
        create(&mut window, "Full phrases");
        let folder = TempDir::new("captions-taken");
        let taken = folder.path().join("фильм.srt");
        std::fs::write(&taken, "чужие субтитры").unwrap();
        let again = confirms.then(|| taken.clone());
        let typed = std::iter::once(folder.path().join("фильм")).chain(again);
        let suggested = save_as(&mut window, typed.collect());

        assert_eq!(
            suggested.get(1),
            Some(&taken),
            "спросили снова полным именем"
        );
        let kept = std::fs::read_to_string(&taken).unwrap();
        if confirms {
            assert!(kept.contains("раз два три четыре"), "{kept}");
        } else {
            assert_eq!(kept, "чужие субтитры");
            let notice = window.app().state.last_notice.clone().unwrap_or_default();
            assert!(notice.contains("already exists"), "{notice}");
        }
    }
}

#[test]
fn an_unusual_frame_still_gets_captions_that_fit() {
    for (width, height) in [(1080, 1920), (3840, 2160), (400, 400)] {
        let frame = FrameSize::new(width, height).unwrap();
        for length in crate::captions::CaptionLength::ALL {
            let size = length.fresh_dress(frame).text.style().format.size;
            assert!(size >= 20.0, "{width}×{height}: {size}");
        }
    }
}

/// Час речи: пересоздать субтитры и перекрасить их все можно без заметной паузы.
#[test]
fn an_hour_of_speech_is_captioned_and_restyled_quickly() {
    let mut window = heard();
    let line = window.app().state.transcript.lines[0].clone();
    let shifted = |by: f64| {
        let by = seconds(by).ticks();
        let moved = |at: Time| Time::from_ticks(at.ticks() + by);
        let mut line = line.clone();
        (line.start, line.end) = (moved(line.start), moved(line.end));
        for word in &mut line.words {
            (word.start, word.end) = (moved(word.start), moved(word.end));
        }
        line
    };
    let lines: Vec<_> = (0..1200)
        .map(|index| shifted(f64::from(index) * 3.0))
        .collect();
    window.app().state.transcript.lines = lines.into();
    let started = std::time::Instant::now();
    let length = crate::captions::CaptionLength::Phrases;
    window.app().create_captions(length);
    let created = started.elapsed();
    let clips = window.clips(TrackKind::Text);
    assert!(clips.len() >= 1200, "{}", clips.len());
    let clip = clips[0].id();
    let started = std::time::Instant::now();
    window
        .app()
        .apply_actions(vec![EditorAction::Command(EditorCommand::EditClipText {
            clip,
            edit: TextEdit::Switch {
                layer: TextLayer::Plate,
                on: true,
            },
        })]);
    let restyled = started.elapsed();
    println!("прогон: создание {created:?}, перекраска {restyled:?}");
    // Сборка для тестов в разы медленнее обычной, поэтому запас большой.
    assert!(created.as_secs_f64() < 5.0, "{created:?}");
    assert!(restyled.as_secs_f64() < 1.0, "{restyled:?}");
}
