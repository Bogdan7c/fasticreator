//! Редактор убили: `kill -9`, обрыв питания, вылет видеокарты. Проститься он не успел, и работа человека — только то, что к этому мигу уже
//! лежало на диске.
//!
//! Окно здесь настоящее и живёт отдельным процессом, а следующий запуск — другое окно. После правки кадров у него нет вовсе: беречь работу их
//! отсутствие не мешает.
#![cfg(target_os = "linux")]
use super::{
    foreign::{foreign, markers_in},
    *,
};
use crate::{
    gpu_textures::{GpuSession, GpuTextures},
    painter::{Finish, Painter},
    project_file::{Locks, OwnFile},
    session::project::SafePlaces,
    ui::confirm::CopyAnswer,
};
use gpu::Format;
use std::{
    os::unix::fs::PermissionsExt as _,
    path::Path,
    process::{Child, Command, Stdio},
    time::Instant,
};

/// Папка, в которой живёт окно соседнего процесса. Есть переменная — этот процесс и есть окно.
const FOLDER: &str = "FASTICREATOR_TEST_KILLED_WINDOW";
/// Проект, который окно открывает. Нет переменной — он новый.
const FILM: &str = "FASTICREATOR_TEST_KILLED_FILM";
/// Срок страховочной копии: меньше настройка не разрешает.
const EVERY: Duration = Duration::from_secs(5);
/// Дольше этого ничего здесь не ждут: машина бывает и занята.
const PATIENCE: Duration = Duration::from_secs(60);
/// Столько меток ставят в окне, пока его не убили.
const EDITS: usize = 3;

/// Что с файлом проекта, когда работу уже не записать.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Trouble {
    /// Имени у проекта ещё нет.
    Nameless,
    /// Проект открыт в другом окне.
    OpenElsewhere,
    /// Человек автосохранение выключил.
    AutosaveIsOff,
    /// Файл, пока его правили, поменяла другая программа.
    ChangedOutside,
    /// Диск под файлом завис.
    Hung,
    /// Ни в личную папку, ни рядом с проектом копии не положить: остаётся запасная.
    OnlySpareIsLeft,
}

/// Не проверка, а само окно: соседняя запускает его отдельным процессом и убивает. Просто так оно ничего не делает.
#[test]
fn the_killed_window_itself() {
    let Some(folder) = std::env::var_os(FOLDER).map(PathBuf::from) else {
        return;
    };
    let card = media_engine::test_support::gpu();
    let painter = Painter::new(card.clone(), Format::Rgba8, Finish::Repeatable).unwrap();
    let session = GpuSession {
        gpu: card,
        textures: Arc::new(GpuTextures::new(painter)),
        wake: Arc::new(|| ()),
    };
    let settings = folder.join("workspace.toml");
    let request = StartRequest {
        fixture: None,
        workspace_path: Some(settings.clone()),
        project_path: std::env::var_os(FILM).map(PathBuf::from),
    };
    let black_box = crate::app::black_box_desk::start_black_box(Some(&settings));
    let mut app = EditorApp::start(AppConfig::default(), request, session, black_box).unwrap();
    app.wait_for_opening();
    fs::write(folder.join("opened"), "").unwrap();
    until("знака", || folder.join("begin").exists());
    for second in 1..=EDITS {
        edit_document(&mut app, second as f64);
    }
    fs::write(folder.join("edited"), "").unwrap();
    // Дальше окно свёрнуто: до самого конца ни кадра.
    std::thread::sleep(PATIENCE * 2);
}

fn until(what: &str, is_so: impl Fn() -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !is_so() {
        assert!(Instant::now() < deadline, "так и нет: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Окно соседнего процесса. Что бы с проверкой ни случилось, его не станет.
struct Window(Child);

impl Window {
    /// Всё личное — в папке проверки: ни настроек, ни полок, ни копий человека оно не видит.
    fn open(folder: &TempDir, film: Option<&Path>) -> Self {
        let mut window = Command::new(std::env::current_exe().unwrap());
        let itself = "app::save_tests::killed::the_killed_window_itself";
        window.args(["--exact", itself, "--nocapture"]);
        window.env(FOLDER, folder.path());
        if let Some(film) = film {
            window.env(FILM, film);
        }
        engine::test_program::lives_in(&mut window, folder.path());
        window.stdout(Stdio::null()).stderr(Stdio::inherit());
        Self(window.spawn().unwrap())
    }
}

impl Drop for Window {
    /// `kill -9`: сказать последнее слово окну не дают.
    fn drop(&mut self) {
        self.0.kill().unwrap();
        self.0.wait().unwrap();
    }
}

fn becomes_a_pipe(path: &Path) {
    fs::remove_file(path).unwrap();
    let made = Command::new("mkfifo").arg(path).status();
    assert!(made.unwrap().success());
}

/// Правили, подождали срок, и программу убили. Следующий запуск предлагает ровно эту работу, открывает её, и она вся на месте. А то, что лежит в файле
/// проекта, осталось каким было.
#[test]
fn killed_after_a_while_the_editor_loses_nothing() {
    // Окна живут рядом: ждать срока пришлось бы каждому, а друг другу они не мешают.
    std::thread::scope(|scope| {
        for trouble in [
            Trouble::Nameless,
            Trouble::OpenElsewhere,
            Trouble::AutosaveIsOff,
            Trouble::ChangedOutside,
            Trouble::Hung,
            Trouble::OnlySpareIsLeft,
        ] {
            scope.spawn(move || killed_in(trouble));
        }
    });
}

fn killed_in(trouble: Trouble) {
    let folder = TempDir::on_disk("killed");
    let films = TempDir::on_disk("killed-film");
    let film = films.file("film.fcreator");
    let autosave = trouble != Trouble::AutosaveIsOff;
    let every = EVERY.as_secs();
    // Зависнуть файл должен под самим автосохранением: поэтому срок у него такой же.
    let autosave_every = if trouble == Trouble::Hung { every } else { 30 };
    let settings = format!(
        "version = 2\nautosave = {autosave}\nautosave_seconds = {autosave_every}\n[unsaved_work]\nevery_seconds = {every}\n",
    );
    fs::write(folder.file("workspace.toml"), settings).unwrap();
    let is_named = trouble != Trouble::Nameless;
    if is_named {
        fs::write(&film, foreign(2)).unwrap();
    }
    let elsewhere = (trouble == Trouble::OpenElsewhere)
        .then(|| OwnFile::read(&film, &Locks::default()).unwrap());
    let own = crate::personal_home::within(&folder.file("data"));
    let kept_in = match trouble {
        Trouble::OnlySpareIsLeft => {
            // Вместо папки программы лежит файл.
            fs::create_dir_all(own.parent().unwrap()).unwrap();
            fs::write(&own, "").unwrap();
            fs::set_permissions(films.path(), fs::Permissions::from_mode(0o500)).unwrap();
            let user = rustix::process::getuid().as_raw();
            folder.file("spare").join(format!("fasticreator-{user}"))
        }
        _ => own.clone(),
    };
    let window = Window::open(&folder, is_named.then_some(&*film));
    until("окна", || folder.file("opened").exists());
    match trouble {
        Trouble::ChangedOutside => fs::write(&film, foreign(7)).unwrap(),
        Trouble::Hung => becomes_a_pipe(&film),
        _ => {}
    }
    let in_file = trouble != Trouble::Hung && is_named;
    let before = in_file.then(|| fs::read(&film).unwrap());
    fs::write(folder.file("begin"), "").unwrap();
    until("правок", || folder.file("edited").exists());
    let edited_at = Instant::now();

    let marks = if is_named { EDITS + 2 } else { EDITS };
    let copies = kept_in.join("Unsaved projects");
    until("копии всей работы", || {
        let Ok(names) = fs::read_dir(&copies) else {
            return false;
        };
        let mut names = names.map(|entry| entry.unwrap().path());
        names.any(|path| {
            path.extension().is_some_and(|own| own == "fcreator")
                && load_document(&path).is_ok_and(|own| own.document.markers().len() == marks)
        })
    });
    let took = edited_at.elapsed();
    drop(window);
    drop(elsewhere);
    // Запас — на занятую машину: срок держит не она.
    assert!(took < EVERY * 4, "{trouble:?}: копии ждали {took:?}");

    let mut next = app_with_files(None, None, Box::new(AtomicProjectWriter::new()));
    let spare = folder.file("spare");
    next.keep_copies_in(SafePlaces::of(Some(own), [spare]));
    next.answer_copy_question(CopyAnswer::Open);
    next.wait_for_opening();
    assert_eq!(next.document().markers().len(), marks, "{trouble:?}");
    assert_eq!(next.controller.save_state(), SaveState::Dirty);
    if let Some(before) = before {
        assert_eq!(
            fs::read(&film).unwrap(),
            before,
            "{trouble:?}: файл тронули"
        );
        let expected = if trouble == Trouble::ChangedOutside {
            7
        } else {
            2
        };
        assert_eq!(markers_in(&film), expected);
        assert_eq!(
            left_in_real_folders(&film),
            [] as [PathBuf; 0],
            "{trouble:?}"
        );
    }
}

/// Копии этого проекта в запасных папках, общих для всей машины. Живой редактор человека нашёл бы их и предложил открыть.
fn left_in_real_folders(film: &Path) -> Vec<PathBuf> {
    let film = film.to_str().unwrap();
    let real = engine::test_program::real_spare_folders();
    let users = real.iter().filter_map(|folder| fs::read_dir(folder).ok());
    let users = users.flatten().filter_map(Result::ok);
    let users = users.filter(|user| {
        user.file_name()
            .to_string_lossy()
            .starts_with("fasticreator-")
    });
    let copies = users.filter_map(|user| fs::read_dir(user.path().join("Unsaved projects")).ok());
    let copies = copies.flatten().filter_map(Result::ok);
    let copies = copies.map(|copy| copy.path());
    copies
        .filter(|copy| fs::read_to_string(copy).is_ok_and(|text| text.contains(film)))
        .collect()
}
