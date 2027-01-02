//! Файлы: ввезти, дать вещи другой, найти потерянный, записать субтитры. Рука выбирает файл в системном диалоге, программа называет путь.
use super::*;
use crate::{
    app::picker::{DrawingChoice, FilePicker},
    model::{
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::{ClipSpec, TrackKind},
    },
    session::{
        services::media::fake::{CITIES, SUN, with_pages},
        works::fake::voice,
    },
    test_support::TempDir,
};
use serde_json::json;
use std::{
    path::{Path, PathBuf},
    sync::OnceLock,
};

checked! {
    a_file_is_imported_alike: SOURCE,
    a_drawing_is_imported_alike: DRAWING,
    a_table_is_imported_alike: TABLE,
    a_drawing_takes_another_file_alike: OTHER_DRAWING,
    a_table_takes_another_file_alike: OTHER_TABLE,
    a_lost_file_is_found_alike: FOUND,
    a_file_leaves_the_library_alike: REMOVED,
    a_table_leaves_the_library_alike: REMOVED_TABLE,
    subtitles_are_saved_alike: SUBTITLES,
    a_recording_that_was_cut_off_is_restored_alike: CUT_OFF,
    an_unwanted_voice_is_thrown_away_alike: UNWANTED,
}

/// Папка, одна на все проверки: все исполнители читают одни и те же файлы.
fn file(name: &str) -> PathBuf {
    static FOLDER: OnceLock<TempDir> = OnceLock::new();
    let folder = FOLDER.get_or_init(|| {
        let folder = TempDir::new("stand-files");
        std::fs::copy(voice(), folder.file("voice.wav")).unwrap();
        for (name, content) in [
            ("sun.svg", SUN.to_owned()),
            ("moon.svg", SUN.replace("ff7a3d", "0000ff")),
            ("cities.csv", CITIES.to_owned()),
            ("towns.csv", "City;People\nOdesa;1 010 000\n".to_owned()),
        ] {
            std::fs::write(folder.file(name), content).unwrap();
        }
        folder
    });
    folder.file(name)
}

/// Человек, который в любом диалоге выбирает этот файл.
struct Chooses(PathBuf);

impl FilePicker for Chooses {
    fn pick_project_to_open(&self) -> Option<PathBuf> {
        None
    }
    fn pick_project_to_save(&self, _: &Path) -> Option<PathBuf> {
        None
    }
    fn pick_media_files(&self) -> Vec<PathBuf> {
        vec![self.0.clone()]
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
    fn pick_subtitles_to_save(&self, _: &Path) -> Option<PathBuf> {
        Some(self.0.clone())
    }
    fn pick_drawings(&self, _: DrawingChoice) -> Vec<PathBuf> {
        vec![self.0.clone()]
    }
    fn pick_table_file(&self) -> Option<PathBuf> {
        Some(self.0.clone())
    }
}

fn will_choose(window: &mut Window, name: &str) {
    window.app().save.use_picker(Box::new(Chooses(file(name))));
}

/// Карточка библиотеки с этой подписью: библиотека слева.
fn open_card_menu(window: &mut Window, label: &str) {
    let card = {
        let named = window.harness.get_all_by_label_contains(label);
        let mut in_library = named
            .map(|node| node.rect())
            .filter(|rect| rect.left() < LIBRARY_ENDS);
        in_library.next().expect("карточка").center()
    };
    window.click_at(card, egui::PointerButton::Secondary, Modifiers::NONE);
}

/// Библиотека левее этого.
const LIBRARY_ENDS: f32 = 420.0;

/// Кнопка ввоза стоит правее одноимённого раздела.
fn import_by_hand(window: &mut Window, name: &str) {
    will_choose(window, name);
    window.click("Media");
    let button = {
        let named = window.harness.get_all_by_label("Import");
        let rightmost = named
            .map(|node| node.rect())
            .max_by(|a, b| a.left().total_cmp(&b.left()));
        rightmost.expect("кнопка ввоза").center()
    };
    window.click_at(button, PRIMARY, Modifiers::NONE);
    window.wait_for_files();
}

const SOURCE: Intent = Intent {
    name: "ввезти звук",
    covers: &["media.import"],
    start: Start::plain,
    hand: |window, _| import_by_hand(window, "voice.wav"),
    program: |speaker, _| {
        let input = json!({ "paths": [file("voice.wav")] });
        speaker.work("media.import", input).map(drop)
    },
    ends: DONE,
};

const DRAWING: Intent = Intent {
    name: "ввезти рисунок",
    covers: &["drawing.import"],
    start: Start::plain,
    hand: |window, _| import_by_hand(window, "sun.svg"),
    program: |speaker, _| {
        let input = json!({ "paths": [file("sun.svg")] });
        speaker.work("drawing.import", input).map(drop)
    },
    ends: DONE,
};

const TABLE: Intent = Intent {
    name: "ввезти таблицу",
    covers: &["table.import"],
    start: Start::plain,
    hand: |window, _| import_by_hand(window, "cities.csv"),
    program: |speaker, _| {
        let input = json!({ "paths": [file("cities.csv")] });
        speaker.work("table.import", input).map(drop)
    },
    ends: DONE,
};

/// Проект, в котором уже есть рисунок и таблица из файлов. Рисунок стоит на дорожке и попадает в сверяемый кадр.
fn with_both() -> Start {
    let mut start = Start::plain();
    start.project = with_pages(start.project, &file("sun.svg"), &file("cities.csv"));
    let drawing = start.project.compounds().iter().next().expect("рисунок");
    let shown = ClipSpec::compound(drawing, seconds(0.5)).unwrap();
    let track = start.project.add_track(TrackKind::Video, "V1");
    start.project.add_clip(track, shown).unwrap();
    start
}

/// Имя файла в инспекторе — кнопка. Так же подписаны плитка библиотеки и клип, но инспектор правее их всех.
fn click_in_inspector(window: &mut Window, label: &str) {
    for is_shown in [false, true] {
        {
            let named = window
                .harness
                .get_all_by_role_and_label(Role::Button, label);
            let button = named.max_by(|a, b| a.rect().left().total_cmp(&b.rect().left()));
            let button = button.expect("такой кнопки нет");
            if is_shown {
                button.click();
            } else {
                button.scroll_to_me();
            }
        }
        window.settle();
    }
}

const OTHER_DRAWING: Intent = Intent {
    name: "другой файл рисунка",
    covers: &["drawing.refresh"],
    start: with_both,
    hand: |window, start| {
        will_choose(window, "moon.svg");
        click_chip(window, &start.compound().1);
        click_in_inspector(window, "sun.svg");
        window.wait_for_files();
    },
    program: |speaker, start| {
        let input = json!({ "graphic": start.compound().0, "path": file("moon.svg") });
        speaker.work("drawing.refresh", input).map(drop)
    },
    ends: DONE,
};

const OTHER_TABLE: Intent = Intent {
    name: "другой файл таблицы",
    covers: &["table.refresh"],
    start: with_both,
    hand: |window, _| {
        will_choose(window, "towns.csv");
        window.click("Media");
        open_card_menu(window, "cities.csv");
        window.click("Choose another file…");
        window.wait_for_files();
    },
    program: |speaker, start| {
        let table = start.project.tables().iter().next().expect("таблица");
        let table = format!("table:{}", table.id().value());
        let input = json!({ "table": table, "path": file("towns.csv") });
        speaker.work("table.refresh", input).map(drop)
    },
    ends: DONE,
};

const LOST: &str = "lost-take.wav";

/// Монтаж, а в библиотеке ещё и файл, которого на диске нет и который никто не играет.
fn with_lost() -> Start {
    let mut start = Start::plain();
    let streams = MediaStreams::only(MediaKind::Audio);
    let lost = MediaSourceSpec::new(LOST, streams, seconds(1.0));
    let lost = lost.with_path(file(LOST).to_str().unwrap());
    start.project.add_source(lost).unwrap();
    start
}

/// Имя этого файла для программы.
fn lost_media(start: &Start) -> String {
    let mut sources = start.project.media_sources().iter();
    let lost = sources.find(|own| own.name() == LOST).expect("источник");
    format!("media:{}", lost.id().value())
}

const REMOVED: Intent = Intent {
    name: "убрать файл из библиотеки",
    covers: &["media.remove"],
    start: with_lost,
    hand: |window, _| {
        window.click("Media");
        open_card_menu(window, LOST);
        window.click("Remove from library");
    },
    program: |speaker, start| {
        let input = json!({ "media": lost_media(start) });
        ask(speaker, "media.remove", input)
    },
    ends: DONE,
};

const REMOVED_TABLE: Intent = Intent {
    name: "убрать таблицу из библиотеки",
    covers: &["table.remove"],
    start: with_both,
    hand: |window, _| {
        window.click("Media");
        open_card_menu(window, "cities.csv");
        window.click("Remove from library");
    },
    program: |speaker, start| {
        let table = start.project.tables().iter().next().expect("таблица");
        let table = format!("table:{}", table.id().value());
        ask(speaker, "table.remove", json!({ "table": table }))
    },
    ends: DONE,
};

const FOUND: Intent = Intent {
    name: "найти потерянный файл",
    covers: &["media.source.relink"],
    start: with_lost,
    hand: |window, _| {
        will_choose(window, "voice.wav");
        window.click("Media");
        open_card_menu(window, LOST);
        window.click("Locate missing file…");
        wait_until(window, "файл проверен", |window| {
            window.app().relinks.is_empty()
        });
    },
    program: |speaker, start| {
        let input = json!({ "media": lost_media(start), "path": file("voice.wav") });
        speaker.work("media.source.relink", input).map(drop)
    },
    ends: DONE,
};

/// Проекта запись не касается, поэтому след её — сам файл — сверяет намерение.
const SUBTITLES: Intent = Intent {
    name: "субтитры в файл",
    covers: &["captions.export"],
    start: || {
        let captions = json!({ "captions": [
            { "text": "раз два", "timeline": { "start": "1s", "end": "2s" } },
        ]});
        Start::plain().prepared(&[("captions.place", captions)])
    },
    hand: |window, _| {
        will_choose(window, SAVED);
        window.click("Captions");
        click_shown(window, "Export SRT");
        window.wait_for_files();
        take_saved();
    },
    program: |speaker, _| {
        let input = json!({ "path": file(SAVED) });
        speaker.work("captions.export", input)?;
        take_saved();
        Ok(())
    },
    ends: Ends::Outside,
};

/// Запись голоса, которую никто не дописал. Рука отвечает на вопрос окна, программа находит её сама.
const CUT_OFF: Intent = Intent {
    name: "вернуть недописанную запись голоса",
    covers: &["voice.find_unfinished", "voice.restore"],
    start: Start::plain,
    hand: |window, _| {
        let home = cut_off_again(TO_RESTORE);
        window.app().data_folder = Some(home);
        // Ищет окно само, в ближайшем кадре.
        window.settle();
        wait_until(window, "вопроса", |window| {
            window.app().modal_blocks_editor_input()
        });
        // Свежий вопрос первые кадры ещё встаёт на своё место.
        window.settle();
        window.click("Restore");
        window.wait_for_files();
    },
    program: |speaker, _| {
        let folder = cut_off_again(TO_RESTORE).join(VOICES);
        let found = speaker.work("voice.find_unfinished", json!({ "folders": [folder] }))?;
        let cut_off = &found[0]["found"][0];
        let shown = json!({ "file": cut_off["file"], "sign": cut_off["sign"] });
        let restored = speaker.work("voice.restore", shown)?;
        let input = json!({ "paths": [restored[0]["file"]] });
        speaker.work("media.import", input).map(drop)
    },
    ends: DONE,
};

/// Она не нужна. Рука отвечает дважды, программа называет файл и примету, с которой его нашла.
const UNWANTED: Intent = Intent {
    name: "убрать недописанную запись голоса",
    covers: &["voice.find_unfinished", "voice.discard"],
    start: Start::plain,
    hand: |window, _| {
        let home = cut_off_again(TO_DISCARD);
        window.app().data_folder = Some(home);
        // Ищет окно само, в ближайшем кадре.
        window.settle();
        wait_until(window, "вопроса", |window| {
            window.app().modal_blocks_editor_input()
        });
        for answer in ["Remove\u{2026}", "Move to trash"] {
            window.settle();
            window.click(answer);
        }
        window.wait_for_files();
        take_thrown();
    },
    program: |speaker, _| {
        let folder = cut_off_again(TO_DISCARD).join(VOICES);
        let found = speaker.work("voice.find_unfinished", json!({ "folders": [folder] }))?;
        let cut_off = &found[0]["found"][0];
        let input = json!({ "file": cut_off["file"], "sign": cut_off["sign"] });
        speaker.work("voice.discard", input)?;
        take_thrown();
        Ok(())
    },
    ends: Ends::Outside,
};

/// Запись лежит в корзине проверок, и это она сама, а на прежнем месте её нет. Имя у неё там новое: прежде чем отдать, её берут в сторону и сверяют уже там.
fn take_thrown() {
    let folder = file(TO_DISCARD).join(VOICES);
    let files = std::fs::read_dir(folder).unwrap();
    let files: Vec<_> = files.map(|own| own.unwrap().path()).collect();
    let [thrown] = &files[..] else {
        panic!("{files:?}");
    };
    assert!(thrown.extension().is_some_and(|end| end == "thrown"));
    let same = TempDir::new("thrown");
    let same = media_engine::recording::leave_unfinished(same.path(), 1);
    assert_eq!(std::fs::read(thrown).unwrap(), std::fs::read(same).unwrap());
}

const VOICES: &str = "Voice recordings";
/// Папка у каждого намерения своя: проверяют их разом.
const TO_RESTORE: &str = "cut off";
const TO_DISCARD: &str = "not wanted";

/// Кладёт запись заново: каждый исполнитель возвращает её сам, и ложится она под одним и тем же именем.
fn cut_off_again(home: &str) -> PathBuf {
    let home = file(home);
    let _ = std::fs::remove_dir_all(&home);
    media_engine::recording::leave_unfinished(&home.join(VOICES), 1);
    home
}

const SAVED: &str = "film.srt";

/// Проверяет записанное и убирает: место обязано быть свободным и для следующего.
fn take_saved() {
    let saved = std::fs::read_to_string(file(SAVED)).expect("файл не записан");
    assert!(saved.contains("00:00:01,000 --> 00:00:02,000"), "{saved}");
    assert!(saved.contains("раз два"), "{saved}");
    std::fs::remove_file(file(SAVED)).unwrap();
}
