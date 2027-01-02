//! Шаблон целиком: сохранить, найти на полке, прочитать в другом проекте.
use super::*;
use crate::model::knowledge::Knowledge;
use crate::personal_file::IfTaken;
use crate::test_support::DirectEdits;
use crate::{
    model::{
        ids::MediaId,
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::{ClipSpec, LinkPolicy, Speed, TrackKind},
        settings::{FrameSize, ProjectSettings},
        text::{FontChange, TextEdit},
        time::{Time, TimeRange},
    },
    project_file::Renumbering,
    test_support::TempDir,
};
use lettering::Fonts;

const MONO: &[u8] = include_bytes!("../theme/fonts/JetBrainsMono-Regular.ttf");

struct Studio {
    folder: TempDir,
    shelf: TemplateFolder,
    fonts: Fonts,
}

impl Studio {
    fn new(name: &str) -> Self {
        let folder = TempDir::new(name);
        let fonts = Fonts::new();
        Self {
            shelf: TemplateFolder::new(places(&folder), fonts.clone()),
            fonts,
            folder,
        }
    }

    /// Плашка: титр своим шрифтом и картинка с диска.
    fn plate(&self) -> Project {
        let family = self.fonts.import(MONO.to_vec()).unwrap().remove(0);
        let picture = self.folder.file("face.png");
        std::fs::write(&picture, b"not really a picture").unwrap();
        let mut project = Project::new(ProjectSettings::default());
        let span = TimeRange::new(Time::ZERO, Time::try_from_secs_f64(3.0).unwrap()).unwrap();
        let media = still(&mut project, &picture);
        let picture = ClipSpec::media("face", media, span, Time::ZERO, Speed::NORMAL);
        let mut clips = Vec::new();
        for (kind, spec) in [
            (TrackKind::Video, picture),
            (TrackKind::Text, ClipSpec::text("Name", "Anna", span)),
        ] {
            let track = project.add_track(kind, "");
            clips.push(project.add_clip(track, spec).unwrap());
        }
        let font = TextEdit::Font(FontChange::Family(family));
        project
            .edit_clip_text(clips[1], font, &Knowledge::default())
            .unwrap();
        let folded = project
            .fold_into_compound(&clips, LinkPolicy::PreserveLinks)
            .unwrap();
        project.tie_together(&Knowledge::default());
        project
            .parcel_of(folded.clips[0], &Knowledge::default())
            .unwrap()
    }

    fn save(&mut self, name: &str, parcel: Project) -> Result<TemplateMark, TemplateError> {
        let saved = self.shelf.save(name, parcel, IfTaken::AddNumber);
        saved.map(|saved| saved.mark)
    }

    /// Содержимое полки, когда папка успокоилась.
    fn shelf(&mut self) -> Vec<ShelvedTemplate> {
        let looks = (0..3).filter_map(|_| self.shelf.look()).last();
        looks.expect("на полке что-то сменилось").all
    }
}

fn places(folder: &TempDir) -> ShelfPlaces {
    ShelfPlaces {
        templates: folder.file("templates"),
        files: folder.file("files"),
        fonts: Some(folder.file("fonts")),
        most_bytes: 1 << 20,
    }
}

fn still(project: &mut Project, path: &Path) -> MediaId {
    let streams = MediaStreams::only(MediaKind::Video);
    let length = Time::try_from_secs_f64(10.0).unwrap();
    let spec = MediaSourceSpec::new("face.png", streams, length).into_still_image();
    let spec = spec.with_video_frame_size(FrameSize::new(640, 480).unwrap());
    let spec = spec.with_path(path.to_str().unwrap());
    project.add_source(spec).unwrap()
}

/// На другом компьютере нет ни картинки, ни шрифта: оба приезжают внутри файла.
#[test]
fn a_template_brings_its_picture_and_its_font() {
    let mut author = Studio::new("template-author");
    let plate = author.plate();
    let family = plate.font_families().remove(0);
    let mark = author.save("Lower: third?", plate).unwrap();
    let file = author
        .folder
        .file("templates")
        .join("Lower  third.fcreatortemplate");
    std::fs::remove_file(author.folder.file("face.png")).unwrap();

    let mut reader = Studio::new("template-reader");
    assert!(!reader.fonts.has_family(&family));
    let brought = reader.shelf.import(&file, None, IfTaken::Refuse).unwrap();
    assert_eq!(brought.mark, mark);
    let shelf = reader.shelf();
    let [shelved] = shelf.as_slice() else {
        panic!("на полке один шаблон: {shelf:?}")
    };
    assert_eq!(
        (shelved.name.as_str(), shelved.trouble()),
        ("Lower  third", None)
    );
    let template = shelved.content.as_ref().unwrap();
    assert_eq!(template.mark, mark);
    assert!(reader.fonts.has_family(&family));
    let shift = 100;
    let numbers = Renumbering {
        shift,
        ..Renumbering::default()
    };
    for project in [&template.project, &template.renumbered(numbers).unwrap()] {
        let source = &project.media_sources()[0];
        let content = std::fs::read(source.asset_path().unwrap()).unwrap();
        assert_eq!(content, b"not really a picture");
    }
    // Шрифт остаётся и после перезапуска.
    assert_eq!(
        std::fs::read_dir(reader.folder.file("fonts"))
            .unwrap()
            .count(),
        1
    );
}

/// Новое издание ложится в тот же файл: номер прежний, издание другое.
#[test]
fn a_new_edition_replaces_the_file() {
    let mut studio = Studio::new("template-edition");
    let first = studio.save("Plate", studio.plate()).unwrap();
    let path = studio.shelf()[0].path.clone();
    let mut changed = studio.plate();
    let subject = changed.parcel_subject().unwrap();
    changed.rename_compound(subject, "Other").unwrap();
    let second = studio.shelf.save_edition(&path, changed.clone());
    let second = second.unwrap().mark;
    assert_eq!(second.key, first.key);
    assert_ne!(second.edition, first.edition);
    let shelf = studio.shelf();
    assert_eq!(shelf.len(), 1);
    assert_eq!(shelf[0].path, path);
    assert_eq!(shelf[0].content.as_ref().unwrap().mark, second);

    // Файл сменили другой рукой, и полка этого ещё не видела: чужое остаётся.
    std::fs::write(&path, b"someone else's work").unwrap();
    let late = studio.shelf.save_edition(&path, changed);
    assert!(matches!(late, Err(TemplateError::MovedOn)), "{late:?}");
    assert_eq!(std::fs::read(&path).unwrap(), b"someone else's work");
}

/// Пока новое издание писали, файл сменили другой рукой. Взгляд до записи этого не застал, а второй стоит вплотную к переезду: чужое остаётся, и черновика рядом нет.
#[test]
fn a_template_replaced_while_the_new_edition_was_written_stays() {
    use super::store::{Over, put_whole};
    use document::file_stamp::FileStamp;
    use std::io::{Error, ErrorKind, Write as _};
    let folder = TempDir::new("template-late-edition");
    let path = folder.file("Plate.fcreatortemplate");
    std::fs::write(&path, b"former edition").unwrap();
    let seen = FileStamp::at(&path).unwrap();
    let put = put_whole::<Error>(&path, Over::Same(seen), |target| {
        std::fs::write(&path, b"someone else's work")?;
        target.write_all(b"new edition")
    });
    assert_eq!(put.unwrap_err().kind(), ErrorKind::AlreadyExists);
    assert_eq!(std::fs::read(&path).unwrap(), b"someone else's work");
    assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 1);
}

/// Ту же графику сохранили после посторонних правок проекта: издание прежнее, и обновлять по нему нечего.
#[test]
fn the_same_graphic_is_the_same_edition() {
    let mut studio = Studio::new("template-same-edition");
    let first = studio.save("Plate", studio.plate()).unwrap();
    let mut later = studio.plate();
    later.add_track(TrackKind::Text, "");
    later.remove_all_empty_tracks();
    assert!(later.free_number() > studio.plate().free_number());
    let second = studio.save("Plate again", later).unwrap();
    assert_eq!(second.edition, first.edition);
}

#[test]
fn a_missing_picture_and_a_heavy_one_are_named() {
    let mut studio = Studio::new("template-refusals");
    let plate = studio.plate();
    std::fs::write(studio.folder.file("face.png"), vec![1; 2 << 20]).unwrap();
    let heavy = studio.save("Plate", plate.clone());
    assert!(
        matches!(
            heavy,
            Err(TemplateError::NotPacked(PackError::TooLarge { .. }))
        ),
        "{heavy:?}"
    );
    std::fs::remove_file(studio.folder.file("face.png")).unwrap();
    let missing = studio.save("Plate", plate).unwrap_err().to_string();
    assert_eq!(missing, "“face.png” is missing");
    // Неудача не оставляет ни файла, ни черновика.
    let left = std::fs::read_dir(studio.folder.file("templates"));
    assert_eq!(left.map_or(0, Iterator::count), 0);
}

/// Убранный шаблон не стёрт, а картинка, на которую ссылаются проекты, остаётся на месте.
#[test]
fn removing_a_template_keeps_what_projects_use() {
    let mut studio = Studio::new("template-removed");
    studio.save("Plate", studio.plate()).unwrap();
    let shelved = studio.shelf().remove(0);
    let template = shelved.content.unwrap();
    let picture = template.project.media_sources()[0]
        .asset_path()
        .unwrap()
        .to_owned();
    studio.shelf.remove(&shelved.path).unwrap();
    assert!(studio.shelf().is_empty());
    assert!(Path::new(&picture).exists());
    let removed = studio.folder.file("templates").join(REMOVED_FOLDER);
    assert_eq!(std::fs::read_dir(removed).unwrap().count(), 1);
}

#[test]
fn a_renamed_template_is_the_same_template() {
    let mut studio = Studio::new("template-renamed");
    let mark = studio.save("Plate", studio.plate()).unwrap();
    studio.save("Second", studio.plate()).unwrap();
    let path = studio.shelf()[0].path.clone();
    let taken = studio.shelf.rename(&path, "Second", IfTaken::Refuse);
    assert!(matches!(taken, Err(TemplateError::Taken)), "{taken:?}");
    let renamed = studio.shelf.rename(&path, "Second", IfTaken::AddNumber);
    assert_eq!(renamed.unwrap().file_stem().unwrap(), "Second 2");
    let shelf = studio.shelf();
    let names: Vec<_> = shelf.iter().map(|it| it.name.as_str()).collect();
    // Занятое имя получает номер: чужой файл не затёрт.
    assert_eq!(names, ["Second", "Second 2"]);
    assert_eq!(shelf[1].content.as_ref().unwrap().mark, mark);
}

/// Файл сменили другой рукой между последним взглядом и переездом: чужую работу под прежним именем не уносят и не убирают.
#[test]
fn a_template_changed_since_the_last_look_is_not_moved() {
    let mut studio = Studio::new("template-late-move");
    studio.save("Plate", studio.plate()).unwrap();
    let path = studio.shelf()[0].path.clone();
    std::fs::write(&path, b"someone else's work").unwrap();
    let renamed = studio.shelf.rename(&path, "Other", IfTaken::Refuse);
    assert!(
        matches!(renamed, Err(TemplateError::MovedOn)),
        "{renamed:?}"
    );
    let removed = studio.shelf.remove(&path);
    assert!(
        matches!(removed, Err(TemplateError::MovedOn)),
        "{removed:?}"
    );
    assert_eq!(std::fs::read(&path).unwrap(), b"someone else's work");
}

/// Облако обнуляет присланный файл сразу после того, как его проверили. На полку ложится то, что проверили, а не то, что стало потом.
#[test]
fn what_was_checked_is_what_lands_on_the_shelf() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let mut author = Studio::new("template-sent-once");
    author.save("Plate", author.plate()).unwrap();
    let whole = std::fs::read(author.shelf()[0].path.clone()).unwrap();
    for round in 0..10 {
        let mut reader = Studio::new("template-read-once");
        reader.save("Plate", reader.plate()).unwrap();
        let path = reader.shelf()[0].path.clone();
        let sent = reader.folder.file("sent.fcreatortemplate");
        std::fs::write(&sent, &whole).unwrap();
        // Картинки распаковывают посреди проверки: готова — монтаж в файле уже прочли.
        let pictures = reader.folder.file("files");
        std::fs::remove_dir_all(&pictures).unwrap();
        let is_over = AtomicBool::new(false);
        let brought = std::thread::scope(|scope| {
            scope.spawn(|| {
                let is_ready = |name: std::ffi::OsString| !name.to_string_lossy().starts_with('.');
                while !is_over.load(Ordering::Acquire) {
                    let mut unpacked = std::fs::read_dir(&pictures).into_iter().flatten().flatten();
                    if unpacked.any(|file| is_ready(file.file_name())) {
                        return std::fs::write(&sent, b"").unwrap();
                    }
                }
            });
            let brought = reader.shelf.import(&sent, Some(&path), IfTaken::Replace);
            is_over.store(true, Ordering::Release);
            brought
        });
        assert_eq!(brought.unwrap().path, path);
        assert_eq!(std::fs::read(&path).unwrap(), whole, "{round}");
    }
}

/// Прежнее имя после переезда убрать не дали. Новое снимают, только если под прежним точно тот же файл: иначе оно может быть единственным.
#[cfg(unix)]
#[test]
fn an_undone_move_never_loses_the_only_copy() {
    use super::folder::undo_move;
    let folder = TempDir::new("template-undo");
    let [path, place] = ["Plate", "Other"].map(|name| folder.file(name));
    let denied = || std::io::Error::from(std::io::ErrorKind::PermissionDenied);
    std::fs::write(&place, b"mine").unwrap();
    // Прежнее имя тем временем убрало облако: файл переехал.
    let moved = undo_move(&path, &place, denied());
    assert_eq!(moved.unwrap(), place);
    assert_eq!(std::fs::read(&place).unwrap(), b"mine");
    // Под прежним именем уже чужое: остаются оба.
    std::fs::write(&path, b"other").unwrap();
    assert!(undo_move(&path, &place, denied()).is_err());
    assert_eq!(std::fs::read(&place).unwrap(), b"mine");
    assert_eq!(std::fs::read(&path).unwrap(), b"other");
    // Один файл под двумя именами: лишнее снимают.
    std::fs::remove_file(&path).unwrap();
    std::fs::hard_link(&place, &path).unwrap();
    assert!(undo_move(&path, &place, denied()).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), b"mine");
    assert!(!place.exists());
}

/// Фильм, который назвали шаблоном, на полку не переписывают, и после отказа там не остаётся ни черновика.
#[test]
fn a_sent_film_is_refused_before_it_is_copied() {
    let mut studio = Studio::new("template-film");
    let film = studio.folder.file("film.fcreatortemplate");
    // Места на диске он не занимает, а размер у него настоящий.
    std::fs::File::create(&film)
        .unwrap()
        .set_len(1 << 40)
        .unwrap();
    for (sent, told) in [
        (film.as_path(), "it takes more than 1 MB"),
        (studio.folder.path(), "it is not a template"),
        (
            &studio.folder.file("nothing"),
            "No such file or directory (os error 2)",
        ),
    ] {
        let refused = studio.shelf.import(sent, None, IfTaken::Refuse);
        let Err(TemplateError::WrongFile(TemplateProblem::File(why))) = refused else {
            panic!("{}: {refused:?}", sent.display())
        };
        if cfg!(unix) || told.starts_with("it ") {
            assert_eq!(why, told);
        }
    }
    let left = std::fs::read_dir(studio.folder.file("templates")).unwrap();
    assert_eq!(left.count(), 0);
}

/// Испорченный и чужой файлы видны на полке вместе с причиной и не мешают остальным.
#[test]
fn a_broken_file_tells_why() {
    let mut studio = Studio::new("template-broken");
    studio.save("Good", studio.plate()).unwrap();
    let folder = studio.folder.file("templates");
    std::fs::write(folder.join("Bad.fcreatortemplate"), b"plain text").unwrap();
    std::fs::write(folder.join(".hidden.fcreatortemplate"), b"draft").unwrap();
    std::fs::write(folder.join("notes.txt"), b"text").unwrap();
    let shelf = studio.shelf();
    let troubles: Vec<_> = shelf.iter().map(ShelvedTemplate::trouble).collect();
    let refusal = TemplateProblem::File("it is not a template".to_owned());
    assert_eq!(troubles, [Some(TemplateTrouble::Unusable(&refusal)), None]);
    let brought = studio
        .shelf
        .import(&folder.join("notes.txt"), None, IfTaken::AddNumber);
    assert!(matches!(brought, Err(TemplateError::WrongFile(_))));
}

#[test]
fn awkward_names_become_ordinary_file_names() {
    for (name, file) in [
        ("Lower third", "Lower third"),
        ("../../.bashrc", "bashrc"),
        ("a/b\\c", "a b c"),
        ("  ...  ", "Template"),
        ("", "Template"),
    ] {
        assert_eq!(file_name(name), file);
    }
    assert!(file_name(&"я".repeat(500)).len() <= 180);
}

/// Шаблон копируют на полку. Пока он меняется, его не читают, и тот, кто за полкой смотрит, обязан скоро вернуться.
#[test]
fn a_template_met_half_copied_asks_for_another_look() {
    let mut studio = Studio::new("template-half");
    let file = studio
        .folder
        .file("templates")
        .join("Plate.fcreatortemplate");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    studio.shelf();
    assert!(!studio.shelf.is_restless());
    for part in ["PK", "PK, and more"] {
        std::fs::write(&file, part).unwrap();
        assert!(studio.shelf.look().is_none(), "ещё копируют");
        assert!(studio.shelf.is_restless());
    }
    assert!(studio.shelf.look().is_some(), "улёгся и прочитан");
    assert!(!studio.shelf.is_restless());
}
