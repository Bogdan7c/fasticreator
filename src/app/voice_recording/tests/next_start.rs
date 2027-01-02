//! Что найдёт следующий запуск, если программы не станет прямо сейчас. Готовый файл с хорошим именем — ещё не конец: пока не доказано, что дубль стоит в файле проекта, запись обязаны предложить.
use super::said::{Stage, voices};
use crate::{
    app::{
        Closing, EditorApp,
        close::tests::{closes_unseen, opened_again},
        editing_tests::{PATIENCE, Window, seconds},
        save_tests::saves_as,
        voice_recording::VoiceRecording,
    },
    editor::{DocumentOrigin, EditorAction, EditorCommand},
    ending::Stop,
    model::{
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::Project,
    },
    project_file::{
        AtomicProjectWriter, Grounds, ProjectWriter, WriteError, load_document, save_document,
    },
    session::project::{FileChoice, SafePlaces},
    test_support::TempDir,
    ui::{confirm::CopyAnswer, left_library::LibraryAction, notices},
};
use async_signal::Signal;
use egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable as _;
use futures_util::{StreamExt as _, future, stream};
use gpu::FrameFate;
use media_engine::recording::{
    MicrophoneSign, holder_dies, is_recording_name, is_unfinished_name, leave_unfinished,
    offered_to_the_next_start, project_of,
    stand::{Then, Trouble},
};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    slice::from_ref,
    sync::{Arc, Condvar, Mutex, mpsc},
    time::{Duration, Instant, SystemTime},
};

/// Записи с постоянным именем, которых нет в файле проекта `film`, и следующий запуск о них промолчит. Спрятаны они насовсем: человек о них не узнает.
pub(in crate::app) fn hidden_from_the_next_start(folders: &[PathBuf], film: &Path) -> Vec<PathBuf> {
    // Пока смотрят, запись дописывают и называют. Поэтому порядок один: сперва имена, потом то, что предложат, потом файл проекта.
    let mut named = Vec::new();
    for folder in folders {
        let files = std::fs::read_dir(folder).into_iter().flatten();
        let files = files.map(|own| own.unwrap().path());
        named.extend(files.filter(|own| is_recording_name(own) && !is_unfinished_name(own)));
    }
    let offered = folders
        .iter()
        .flat_map(|own| offered_to_the_next_start(own));
    let offered: BTreeSet<_> = offered.collect();
    let document = load_document(film).unwrap().document;
    let sources = document.media_sources().iter();
    let in_file = sources.filter_map(|own| own.asset_path().map(PathBuf::from));
    let in_file: BTreeSet<_> = in_file.collect();
    // Ненужную убирает сама запись.
    named.retain(|own| !offered.contains(own) && !in_file.contains(own) && own.exists());
    named
}

impl Stage {
    fn nothing_is_hidden(&mut self, when: &str) {
        let folders = self.folders();
        let hidden = hidden_from_the_next_start(&folders, &self.film);
        assert!(hidden.is_empty(), "{when}: о них промолчат: {hidden:?}");
    }

    /// Всё, что предложат.
    fn offered(&mut self) -> Vec<PathBuf> {
        let folders = self.folders().into_iter();
        folders
            .flat_map(|own| offered_to_the_next_start(&own))
            .collect()
    }

    fn everything_falls_silent(&self) {
        self.talker.stand.disk.change(|own| own.hangs = true);
    }

    /// Диск опомнился, когда окна уже нет. Поток записи живёт, пока жива программа, и дописывает.
    fn writes_on_after_the_window(&mut self) {
        self.talker
            .stand
            .disk
            .change(|own| *own = Trouble::default());
        let until = Instant::now() + PATIENCE;
        let folders = self.folders();
        let is_written = |folder: &PathBuf| {
            let files = std::fs::read_dir(folder).into_iter().flatten();
            let mut files = files.map(|own| own.unwrap().path());
            let is_named = |own: &PathBuf| own.extension().is_some_and(|end| end == "wav");
            files.any(|own| is_named(&own) && !is_unfinished_name(&own))
        };
        while !folders.iter().any(is_written) {
            assert!(Instant::now() < until, "запись так и не дописали");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn records_a_take(&mut self) {
        let before = voices(&self.window).len();
        // Второе рядом с прежним окно не откроет.
        self.window.wait_until("закрытого устройства", |window| {
            window.app().microphone() == MicrophoneSign::Off
        });
        self.starts_unseen();
        assert!(self.talker.says(1500));
        self.window.press(Modifiers::NONE, Key::R);
        self.window
            .wait_until("дубля", |window| voices(window).len() > before);
    }

    fn is_saved(&mut self) {
        self.window.press(Modifiers::CTRL, Key::S);
        let until = Instant::now() + PATIENCE;
        loop {
            let app = self.window.app();
            let has_work = app.controller.home().has_work(app.controller.host());
            if app.save.location().is_some() && !app.save.is_writing() && !has_work {
                return;
            }
            let (place, asked) = (app.save.location().map(Path::to_owned), app.save.question());
            let state = (place, app.save.is_writing(), has_work, asked);
            assert!(
                Instant::now() < until,
                "проект не записан: {state:?}, сказано {:?}, вопрос {}",
                app.state.last_notice,
                app.modal_blocks_editor_input()
            );
            self.window.harness.step();
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn closes_for_good(&mut self) {
        let _ = self.window.app().close_is_asked();
        closes_unseen(self.window.app(), &self.calls);
        self.window.app().controller.home().wait_until_tidy();
    }

    fn undoes(&mut self, left: usize) {
        self.window.press(Modifiers::CTRL, Key::Z);
        assert_eq!(
            voices(&self.window).len(),
            left,
            "{:?}",
            self.window.app().state.last_notice
        );
    }
}

/// Программу убивают в любой миг между именем дубля и записью проекта: его предложат. Передумать можно и после записи, поэтому отметка ждёт, пока проект закроют. Закрыли записанный — предлагать
/// нечего: дубль в файле, а отменённый человек убрал сам.
#[test]
fn a_take_is_offered_until_the_project_file_knows_of_it() {
    let mut stage = Stage::new("next-start", 0);
    stage.records_a_take();
    stage.nothing_is_hidden("дубль стоит, а проект не записан");
    stage.is_saved();
    assert_eq!(stage.voices_in_file().len(), 1);
    stage.nothing_is_hidden("проект записан");
    stage.records_a_take();
    stage.undoes(1);
    stage.nothing_is_hidden("отмену ещё не записали");
    stage.is_saved();
    stage
        .window
        .press(Modifiers::CTRL | Modifiers::SHIFT, Key::Z);
    assert_eq!(voices(&stage.window).len(), 2);
    stage.nothing_is_hidden("вернули после записи");
    stage.undoes(1);
    stage.is_saved();
    stage.closes_for_good();
    assert!(stage.offered().is_empty(), "{:?}", stage.offered());
}

/// Первый дубль записан в файл проекта, второй — нет, и программы не стало. Следующий запуск о первом молчит, а второй предлагает и возвращает.
#[test]
fn the_next_start_offers_only_what_the_project_lacks() {
    let mut stage = Stage::new("next-start-again", 0);
    stage.records_a_take();
    stage.is_saved();
    stage.records_a_take();
    let usual = stage.folders().remove(0);
    let second = usual.join("Voice 2.wav");
    let mut stage = stage.dies_and_starts_again();
    assert_eq!(voices(&stage.window).len(), 1);
    stage.window.wait_until("вопроса", |window| {
        window.app().unfinished_voices.is_asked()
    });
    let asked = stage.window.app().unfinished_voices.shown_files();
    assert_eq!(asked, from_ref(&second));
    stage.window.settle();
    // Дубль цел, и оборванным его не называют.
    let title = "A voice recording is not in any saved project.";
    assert!(stage.window.harness.query_by_label(title).is_some());
    stage.window.click("Restore");
    stage.window.wait_until("ввоза", |window| {
        let mut sources = window.app().document().media_sources().iter();
        sources.any(|own| own.asset_path() == second.to_str())
    });
    stage.nothing_is_hidden("возвращённая ещё не записана");
    stage.is_saved();
    stage.closes_for_good();
    assert!(stage.offered().is_empty(), "{:?}", stage.offered());
}

/// Говорили, когда файла у проекта ещё не было, и записи легли в общую папку программы. Потом проект сохранили, и программы не стало. Следующий запуск начинает с пустого проекта и смотрит в ту же папку,
/// но сохранённый дубль узнаёт и молчит о нём: «убрать» отняло бы его у проекта.
#[test]
fn a_take_saved_since_it_was_said_is_not_offered_to_others() {
    let mut stage = Stage::new("next-start-nameless", 0);
    let film = stage.film.with_file_name("named-later.fcreator");
    let app = stage.window.app();
    let empty = Project::new(Default::default());
    app.replace_document(empty, DocumentOrigin::New);
    app.save.use_picker(saves_as(film.clone()));
    let common = stage.folders().remove(0);
    stage.records_a_take();
    let own = common.join("Voice 1.wav");
    assert_eq!(stage.offered(), from_ref(&own), "проект ещё нигде не лежит");
    stage.is_saved();
    assert_eq!(stage.window.app().save.location(), Some(&*film));
    stage.window.app().controller.home().wait_until_tidy();
    assert_eq!(offered_to_the_next_start(&common), from_ref(&own));
    holder_dies(&common);
    let mut stage = stage.dies_and_starts_again();
    stage.window.wait_until("поиска", |window| {
        let app = window.app();
        app.asked_works.is_empty() && offered_to_the_next_start(&common).is_empty()
    });
    stage.window.settle();
    assert!(!stage.window.app().unfinished_voices.is_asked() && own.exists());
}

/// О записи уже спросили, а открыли проект, в котором она и стоит, — например, сбережённую копию. Вопрос уходит: вернуть её значило бы ввезти второй раз, а убрать — отнять у проекта.
#[test]
fn a_question_goes_away_when_the_next_project_has_the_take() {
    let mut stage = Stage::new("next-start-question", 0);
    stage.records_a_take();
    let with_take = stage.film.with_file_name("with-take.fcreator");
    let document = stage.window.app().document().clone();
    save_document(&document, &with_take, &AtomicProjectWriter::new()).unwrap();
    let mut stage = stage.dies_and_starts_again();
    stage.window.wait_until("вопроса", |window| {
        window.app().unfinished_voices.is_asked()
    });
    let app = stage.window.app();
    app.save
        .request_open_file(with_take.clone(), &mut app.controller, &mut app.save_events);
    stage.window.wait_until("другого проекта", |window| {
        window.app().save.location() == Some(&*with_take)
    });
    // Новый поиск начат и кончен.
    stage
        .window
        .wait_until("поиска", |window| window.app().asked_works.is_empty());
    stage.window.settle();
    assert!(!stage.window.app().unfinished_voices.is_asked());
}

/// Записи этой папки, о которых спросило бы соседнее окно, открытое сейчас.
fn asked_by_a_neighbour(data_folder: &Path) -> Vec<PathBuf> {
    let mut neighbour = Window::new();
    neighbour.app().data_folder = Some(data_folder.to_owned());
    neighbour.harness.step();
    neighbour.wait_until("поиска", |window| window.app().asked_works.is_empty());
    neighbour.settle();
    neighbour.app().unfinished_voices.shown_files()
}

/// Программа упала, а работа осталась копией, и дубль стоит в ней. Копию открыли: соседнее окно о записи не спрашивает, иначе по слову человека убрало бы её из-под открытого проекта. Сохранили новым
/// файлом, и программы опять не стало — отметка знает и этот файл.
#[test]
fn a_take_of_an_opened_copy_belongs_to_the_window_that_opened_it() {
    let mut stage = Stage::new("next-start-copy", 0);
    let aside = TempDir::new("next-start-copies");
    let places = SafePlaces::within(aside.path());
    let app = stage.window.app();
    app.keep_copies_in(places.clone());
    app.replace_document(Project::new(Default::default()), DocumentOrigin::New);
    let common = stage.folders().remove(0);
    let data_folder = common.parent().unwrap().to_owned();
    stage.records_a_take();
    stage.window.app().save.copy_is_due();
    stage.window.wait_until("копии", |window| {
        !window.app().save.is_writing() && !places.untold(&[]).is_empty()
    });
    let own = common.join("Voice 1.wav");
    holder_dies(&common);
    let mut stage = stage.dies_and_starts_again();
    assert_eq!(asked_by_a_neighbour(&data_folder), from_ref(&own));
    stage.window.app().keep_copies_in(places);
    stage.window.wait_until("вопроса о копии", |window| {
        window.app().left_over.is_asked()
    });
    stage.window.app().answer_copy_question(CopyAnswer::Open);
    stage
        .window
        .wait_until("копии", |window| voices(window).len() == 1);
    stage.window.app().controller.home().wait_until_tidy();
    assert!(asked_by_a_neighbour(&data_folder).is_empty());
    let film = stage.film.with_file_name("from-copy.fcreator");
    stage.window.app().save.use_picker(saves_as(film.clone()));
    stage.is_saved();
    stage.window.app().controller.home().wait_until_tidy();
    holder_dies(&common);
    assert_eq!(project_of(&own).as_deref(), Some(&*film));
    assert!(asked_by_a_neighbour(&data_folder).is_empty());
}

/// Программа упала, проект открыли снова, и дубль человек убрал сам. Сохранил, закрыл — и больше о записи не спрашивают: решил он. Так и с тем, который стоял в файле, и с тем, который вернули.
#[test]
fn a_take_removed_after_a_crash_is_not_offered_again() {
    for is_saved_before in [true, false] {
        let mut stage = Stage::new("next-start-removed", 0);
        stage.records_a_take();
        if is_saved_before {
            stage.is_saved();
        }
        let mut stage = stage.dies_and_starts_again();
        if !is_saved_before {
            stage.window.wait_until("вопроса", |window| {
                window.app().unfinished_voices.is_asked()
            });
            stage.window.settle();
            stage.window.click(notices::RESTORE_VOICES);
        }
        let source = |window: &mut Window| {
            let document = window.app().document();
            document.media_sources().iter().next().map(|own| own.id())
        };
        stage.window.wait_until("записи в проекте", |window| {
            source(window).is_some() && window.app().asked_works.is_empty()
        });
        stage.nothing_is_hidden("запись в проекте");
        // Занятый источник из библиотеки не убрать: сперва клип.
        for clip in voices(&stage.window) {
            let app = stage.window.app();
            app.state.select_clip(clip.id());
            stage.window.press(Modifiers::NONE, Key::Delete);
        }
        let media = source(&mut stage.window).unwrap();
        let removal = LibraryAction::DeleteSource { media };
        stage.window.app().apply_library_actions(vec![removal]);
        assert_eq!(source(&mut stage.window), None);
        stage.is_saved();
        stage.closes_for_good();
        let offered = stage.offered();
        assert!(
            offered.is_empty(),
            "был в файле: {is_saved_before}: {offered:?}"
        );
    }
}

/// Имени дублю не дали, и в сохранённом проекте он стоит под рабочим. Рядом открыли другой проект: о записи молчат, иначе её предлагали бы каждый запуск и по слову человека отняли бы у первого.
#[test]
fn a_saved_take_without_a_name_is_not_offered_to_others() {
    use crate::test_support::DirectEdits as _;
    let folder = TempDir::new("next-start-unnamed");
    let usual = folder.file("Voice recordings");
    let own = leave_unfinished(&usual, 2);
    let film = folder.file("film.fcreator");
    let mut document = Project::new(Default::default());
    let streams = MediaStreams::only(MediaKind::Audio);
    let source = MediaSourceSpec::new("Voice 1", streams, seconds(2.0));
    let source = source.with_path(&own.to_string_lossy());
    document.add_source(source).unwrap();
    save_document(&document, &film, &AtomicProjectWriter::new()).unwrap();
    let (mut window, ..) = opened_again(&folder);
    window.app().controller.home().wait_until_tidy();
    assert_eq!(voice_sources(&mut window), 1);
    drop(window);
    holder_dies(&usual);
    let another = folder.file("another.fcreator");
    let empty = Project::new(Default::default());
    save_document(&empty, &another, &AtomicProjectWriter::new()).unwrap();
    let mut window = Window::new();
    let app = window.app();
    app.replace_document(empty, DocumentOrigin::New);
    app.save
        .request_open_file(another.clone(), &mut app.controller, &mut app.save_events);
    window.wait_until("другого проекта", |window| {
        let app = window.app();
        app.save.location() == Some(&*another) && app.asked_works.is_empty()
    });
    window.settle();
    assert!(!window.app().unfinished_voices.is_asked() && own.exists());
}

fn voice_sources(window: &mut Window) -> usize {
    let document = window.app().document();
    document.media_sources().iter().count()
}

/// Компьютер выключают, диск голоса молчит и отвечает, когда окно уже простилось, а программа ещё жива. Дубль дописан, имя у него есть, а в проекте его нет.
#[test]
fn a_take_written_after_the_goodbye_is_offered() {
    let mut stage = Stage::new("next-start-late", 0);
    stage.starts_unseen();
    assert!(stage.talker.says(1500));
    stage.everything_falls_silent();
    let app = stage.window.app();
    // Голосу остаётся треть секунды.
    app.last_work.ends_within(Duration::from_millis(2300));
    let _ = app.end_by_system();
    stage.writes_on_after_the_window();
    stage.nothing_is_hidden("дописано после прощания");
}

/// То же, когда человек сам решил не ждать: диск ответил, пока окно разбирали.
#[test]
fn a_take_written_after_stop_and_close_is_offered() {
    let mut stage = Stage::new("next-start-stop", 0);
    stage.starts_unseen();
    assert!(stage.talker.says(1500));
    stage.everything_falls_silent();
    let app = stage.window.app();
    assert_eq!(app.close_is_asked(), Closing::Underway);
    stage
        .calls
        .close_up_to(stage.window.app(), Closing::PersonDecides);
    stage.window.settle();
    stage.window.click(notices::WORKS_CLOSE_STOP);
    closes_unseen(stage.window.app(), &stage.calls);
    stage.writes_on_after_the_window();
    stage.nothing_is_hidden("дописано после «Stop and Close»");
}

/// Диск, который не отвечает, пока не разрешат.
#[derive(Clone, Default)]
struct HungFilm(Arc<(Mutex<FilmDisk>, Condvar)>);

#[derive(Default)]
struct FilmDisk {
    answers: bool,
    is_reached: bool,
}

impl HungFilm {
    fn answers(&self) {
        self.0.0.lock().unwrap().answers = true;
        self.0.1.notify_all();
    }

    /// Просили ли его уже о чём-нибудь.
    fn is_reached(&self) -> bool {
        self.0.0.lock().unwrap().is_reached
    }
}

impl ProjectWriter for HungFilm {
    fn write(
        &self,
        path: &Path,
        bytes: &[u8],
        over: Grounds<'_>,
    ) -> Result<SystemTime, WriteError> {
        let mut disk = self.0.0.lock().unwrap();
        disk.is_reached = true;
        drop(self.0.1.wait_while(disk, |disk| !disk.answers).unwrap());
        AtomicProjectWriter::new().write(path, bytes, over)
    }
}

/// Компьютер выключают, а диск проекта завис целиком: не отвечает ни файл проекта, ни папка записей. Запасная папка здорова. Ожидание проекта голосу не мешает: всё отпущенное ему время он пишется, и к
/// прощанию сказанное уже на диске.
#[test]
fn a_hung_project_file_does_not_take_the_time_of_the_voice() {
    let mut stage = Stage::new("next-start-hung", 0);
    let film = HungFilm::default();
    stage
        .window
        .app()
        .controller
        .home()
        .writes_with(Arc::new(film.clone()));
    // Есть что писать и без голоса.
    changes_work(stage.window.app());
    stage.starts_unseen();
    assert!(stage.talker.says(1500));
    let usual = stage.folders().remove(0);
    stage.talker.stand.disk.change(|own| {
        own.hangs = true;
        own.hangs_in = Some(usual);
    });
    assert!(stage.talker.says(500));
    let app = stage.window.app();
    // Столько остаётся, когда поток, который слышит систему, своё у зависшего файла уже отстоял.
    app.last_work.ends_within(Duration::from_secs(5));
    let _ = app.end_by_system();
    stage.all_is_kept();
    assert_eq!(voices(&stage.window).len(), 1, "дубль не дождались");
    stage.nothing_is_hidden("проект завис");
    film.answers();
}

/// Систему слышит отдельный поток, и первую запись проекта ведёт он. Окно он зовёт раньше, чем встаёт у файла: тот бывает и на зависшем диске.
#[test]
fn the_window_is_asked_before_anybody_waits_for_the_project_file() {
    let mut stage = Stage::new("next-start-asked", 0);
    let film = HungFilm::default();
    let app = stage.window.app();
    app.controller.home().writes_with(Arc::new(film.clone()));
    changes_work(app);
    let (asks, told) = mpsc::channel();
    let seen = film.clone();
    let once = stream::once(future::ready(Ok(Signal::Term))).chain(stream::pending());
    app.end_with_the_system(Stop::on(Box::pin(once)).unwrap(), move || {
        let _ = asks.send(seen.is_reached());
    })
    .unwrap();
    let was_reached = told.recv_timeout(PATIENCE).unwrap();
    // Человек остаётся: иначе тот поток закончил бы и саму проверку.
    film.answers();
    app.last_work.person_stays();
    assert!(!was_reached, "сперва ждали файл");
}

/// Посреди записи открыли другой проект дорогой, которая о голосе не спрашивает: «открыть их версию» или найденную копию. Запись дописывается, и о ней не забывают.
#[test]
fn a_recording_survives_every_change_of_the_project() {
    for is_their_version in [true, false] {
        let mut stage = Stage::new("next-start-roads", 0);
        let another = stage.film.with_file_name("another.fcreator");
        let empty = Project::new(Default::default());
        save_document(&empty, &another, &AtomicProjectWriter::new()).unwrap();
        let aside = TempDir::new("next-start-aside");
        let places = SafePlaces::within(aside.path());
        stage.window.app().keep_copies_in(places);
        stage.starts_unseen();
        assert!(stage.talker.says(1500));
        stage.everything_falls_silent();
        let (film, app) = (stage.film.clone(), stage.window.app());
        let before = app.controller.host().project_turn();
        if is_their_version {
            save_document(&theirs(), &film, &AtomicProjectWriter::new()).unwrap();
            changes_work(app);
            app.save
                .request_save("film", &mut app.controller, &mut app.save_events);
            stage.window.wait_until("вопроса о чужом файле", |window| {
                window.app().save.stuck().is_some()
            });
            stage
                .window
                .app()
                .answer_file_question(FileChoice::OpenTheirs);
        } else {
            app.save
                .request_open_file(another, &mut app.controller, &mut app.save_events);
        }
        stage.window.wait_until("другого проекта", |window| {
            is_another(window.app(), before)
        });
        stage.writes_on_after_the_window();
        stage.nothing_is_hidden("проект сменили");
        // Увидены они со следующим кадром после того, в котором стоят.
        stage.window.wait_until("слов о записи", |window| {
            let app = window.app();
            app.leaving_voices.is_empty() && !app.has_unseen_voice_trouble()
        });
        let told = stage.window.app().words_seen.join(" ");
        assert!(told.contains(notices::VOICE_PROJECT_CLOSED), "{told}");
    }
}

fn changes_work(app: &mut EditorApp) {
    app.apply_actions(vec![EditorAction::Command(EditorCommand::AddMarker {
        at: seconds(3.0),
    })]);
}

fn is_another(app: &mut EditorApp, before: kernel::ProjectTurn) -> bool {
    app.controller.host().project_turn() != before && app.save.opening().is_none()
}

/// Чужая версия того же файла.
fn theirs() -> Project {
    use crate::test_support::DirectEdits as _;
    let mut document = Project::new(Default::default());
    document.add_track(crate::model::project::TrackKind::Audio, "A7");
    document
}

/// Часть сказанного пропала, а окно спрятано. Первый кадр собирают и в нём, но до экрана он не доходит: человек ничего не видел, и само окно не закроется. Показали кадр — слова прочли.
#[test]
fn words_about_a_loss_are_seen_only_on_the_screen() {
    let mut stage = Stage::new("next-start-hidden", 0);
    stage.loses_half_of_it();
    stage.window.app().stand_screen.fate = FrameFate::Queued;
    for _ in 0..3 {
        stage.window.harness.step();
    }
    let app = stage.window.app();
    assert!(app.has_unseen_voice_trouble(), "кадра никто не видел");
    assert_eq!(app.close_is_asked(), Closing::PersonDecides);
    // Слова не гаснут, сколько бы окно ни пряталось.
    for _ in 0..40 {
        stage.window.harness.step();
    }
    let line = stage.window.app().state.last_notice.clone();
    assert!(line.is_some_and(|line| line.contains("of sound is lost")));
    stage.window.app().stand_screen.fate = FrameFate::Completed;
    stage.window.wait_until("увиденных слов", |window| {
        !window.app().has_unseen_voice_trouble()
    });
    let calls = &stage.calls;
    let app = stage.window.app();
    let _ = app.close_is_asked();
    closes_unseen(app, calls);
}

/// Строка сообщений в окне обычной ширины обрезает хвост. Сколько пропало, видно и тогда, и о второй беде тоже.
#[test]
fn the_line_says_first_how_much_is_lost() {
    let mut stage = Stage::new("next-start-line", 0);
    stage.loses_all_of_it();
    let line = stage.visible_line();
    assert!(line.contains("0.50 s of sound is lost"), "видно: {line}");
    // Вторая — рядом с ещё не прочитанной первой.
    stage.window.app().stand_screen.fate = FrameFate::Queued;
    for _ in 0..2 {
        stage.loses_half_of_it();
    }
    let seconds = stage.visible_line();
    let named: f64 = seconds
        .split(" s of sound is lost")
        .next()
        .and_then(|words| words.rsplit(' ').next()?.parse().ok())
        .unwrap_or_default();
    assert!(named >= 0.99, "две пропажи по полсекунды: {seconds}");
}

impl Stage {
    /// Диск отказал раньше, чем подтвердил хоть слово: дубля нет, есть только файл, который предложат вернуть.
    fn loses_all_of_it(&mut self) {
        self.starts_unseen();
        self.everything_falls_silent();
        assert!(self.talker.says(500));
        self.talker.stand.disk.change(|own| {
            own.hangs = false;
            own.bytes_left = Some(0);
            own.then = Then::IsDead;
        });
        self.ends_unseen();
    }

    /// Запись кончается сама. Кадров пока нет, и окно о ней ещё не знает.
    fn ends_unseen(&mut self) {
        let until = Instant::now() + PATIENCE;
        let goes_on = |own: &VoiceRecording| own.unsaved().is_some();
        while self.window.app().voices().any(goes_on) {
            assert!(Instant::now() < until, "запись не кончилась");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Говорит секунду, а на второй половине её диск отказывает насовсем.
    fn loses_half_of_it(&mut self) {
        self.talker
            .stand
            .disk
            .change(|own| *own = Trouble::default());
        self.starts_unseen();
        assert!(self.talker.says(500));
        let until = Instant::now() + PATIENCE;
        while self.window.app().unsaved_voice() != Some(Default::default()) {
            assert!(Instant::now() < until, "первую половину не записали");
            std::thread::sleep(Duration::from_millis(2));
        }
        self.talker.stand.disk.change(|own| {
            own.bytes_left = Some(0);
            own.then = Then::IsDead;
        });
        assert!(self.talker.says(500));
        self.ends_unseen();
    }

    /// Что от строки сообщений осталось на экране.
    fn visible_line(&mut self) -> String {
        for _ in 0..3 {
            self.window.harness.step();
        }
        let wanted = self.window.app().state.last_notice.clone().unwrap();
        let shapes = &self.window.harness.output().shapes;
        let mut texts = shapes.iter().filter_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if text.galley.text() == wanted => Some(&text.galley),
            _ => None,
        });
        let galley = texts.next_back().expect("строки нет на экране");
        let glyphs = galley.rows.iter().flat_map(|row| row.glyphs.iter());
        glyphs.map(|glyph| glyph.chr).collect()
    }
}
