//! Чёрный ящик в живом окне редактора: беда видна в списке с причиной, ручки меняют поведение, отчёт читается
//! обратно, а показанный кадр находит правку, из-за которой нарисован.

mod captures;
mod marks;
mod page;
mod reports;
mod stillness;

use super::{
    EditorApp, black_box_desk::recorder_settings, editing_tests::Window, picker::FilePicker,
};
use crate::preferences::touched::Touched;
use crate::{
    black_box::{BlackBox, Cause, DiskState, Happening, Incident, Step},
    editor::{DocumentOrigin, EditorCommand},
    engine::playback::EnginePlayback,
    engine::{helper_channel::HelperFailure, refusal::EngineRefusal},
    export::RunEvent,
    model::{
        project::{ClipSpec, Project},
        shape::{Shape, ShapeKind},
        time::{Time, TimeRange},
    },
    project_file::AtomicProjectWriter,
    state::settings_window::SettingsPage,
    test_support::TempDir,
    workspace::{
        BlackBoxSettings, Detail, SettingsHome, Workspace, WorkspaceAction, WorkspaceStore,
    },
};
use egui::{Key, Modifiers, accesskit::Role};
use egui_kittest::kittest::Queryable as _;
use gpu::{Presented, Size};
use media_engine::{Gpu, Validation, journal as engine};
use recorder::{FlightRecorder, Folders, Package, Ports};
use std::{
    num::NonZeroUsize,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    thread,
    time::{Duration, Instant},
};
use trace::{FrameId, Id, Label, Recorder, RevisionId, Subsystem, Value, Writer};

static WRITER: Label = Label::thread(Subsystem::Tools, "test.editor");

/// Сколько ждать фоновые потоки, прежде чем считать, что они не ответят.
const PATIENCE: Duration = Duration::from_secs(20);

/// Насколько долго «читается файл» в подделанной заминке.
const SLOW_READ: Duration = Duration::from_millis(120);
const LATE_BY: Duration = Duration::from_millis(130);

/// Редактор с чёрным ящиком над своим журналом: соседние проверки в него не пишут.
struct Bench {
    window: Window,
    journal: Recorder,
    writer: Writer,
}

/// Настройки проверки: фрагмент готов сразу, а не через несколько секунд после беды.
fn quick(change: impl FnOnce(&mut BlackBoxSettings)) -> BlackBoxSettings {
    let mut settings = BlackBoxSettings::default();
    settings.triggers.after = Duration::ZERO;
    change(&mut settings);
    settings
}

impl Bench {
    fn new(settings: BlackBoxSettings) -> Self {
        let mut window = Window::new();
        let recorder = settings.recorder(None);
        let journal = Recorder::new(recorder.rings()).unwrap();
        let context = window.harness.ctx.clone();
        let usual = BlackBoxSettings::default();
        if let Some(touched) = Touched::between(usual, settings) {
            let change = WorkspaceAction::SetBlackBox(Box::new(touched));
            window.app().apply_workspace_action(change, &context);
        }
        let black_box = BlackBox::on(journal.clone(), recorder);
        black_box.captures().attach_window(|| {});
        window.app().black_box = black_box;
        let writer = journal.writer(&WRITER).unwrap();
        Self {
            window,
            journal,
            writer,
        }
    }

    fn open_page(&mut self) {
        self.window.press(Modifiers::CTRL, Key::Comma);
        self.window.app().state.settings.page = SettingsPage::Diagnostics;
        self.window.settle();
    }

    /// Кадр опоздал после долгого чтения файла.
    fn late_frame(&self, number: u64) {
        late_frame(&self.writer, number);
    }

    fn wait(&mut self, what: &str, ready: impl Fn(&mut Window) -> bool) {
        wait(&mut self.window, what, ready);
    }

    /// Сберегает последнюю минуту и ждёт, пока момент допишут. Слова о нём на странице раньше: до того «Save report…» и «Show details» стоят
    /// выключенными, а в имени у них причина.
    fn keep_the_last_minute(&mut self) {
        self.window.click("Keep the last minute");
        self.wait("момент дописан", |window| {
            window.harness.query_by_label("Save report…").is_some()
        });
        assert!(shows(&mut self.window, "You kept this moment"));
    }

    fn wait_for_words(&mut self, words: &str) {
        self.wait(words, |window| shows(window, words));
    }

    fn incidents(&mut self) -> Vec<Incident> {
        incidents(self.window.app())
    }
}

fn late_frame(writer: &Writer, number: u64) {
    let frame = FrameId::new(number);
    let reading = writer.event(&engine::READ).about(frame).start();
    thread::sleep(SLOW_READ);
    drop(reading);
    writer
        .event(&engine::LATE)
        .about(frame)
        .value(Value::duration(LATE_BY))
        .value(Value::duration(Duration::ZERO))
        .send();
}

fn wait(window: &mut Window, what: &str, ready: impl Fn(&mut Window) -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !ready(window) {
        assert!(Instant::now() < deadline, "не дождались: {what}");
        thread::sleep(Duration::from_millis(10));
        window.harness.step();
    }
}

fn shows(window: &mut Window, words: &str) -> bool {
    window
        .harness
        .query_all_by_label_contains(words)
        .next()
        .is_some()
}

fn incidents(app: &mut EditorApp) -> Vec<Incident> {
    let status = app.black_box.status();
    status.map_or_else(Vec::new, |status| app.black_box.incidents(&status))
}

/// Щёлкает по тумблеру, а не по подписи с тем же именем.
fn flip(window: &mut Window, label: &str) {
    let switch = window.harness.get_by_role_and_label(Role::CheckBox, label);
    switch.click();
    window.settle();
}

/// Нажимает кнопку, до которой страницу надо прокрутить.
fn press(window: &mut Window, label: &str) {
    window.harness.get_by_label(label).scroll_to_me();
    window.settle();
    window.click(label);
}

/// Раскрывает всё, чего на первом взгляде нет.
fn open_settings(window: &mut Window) {
    press(window, "Recording settings");
}

#[test]
fn a_late_frame_is_listed_with_its_cause() {
    let mut bench = Bench::new(quick(|settings| settings.set_detail(Detail::Timings)));
    bench.open_page();
    bench.wait_for_words("Nothing has gone wrong");
    bench.late_frame(1);
    bench.wait_for_words("A frame came 130 ms late");
    bench.wait_for_words("eading the video file took long");
}

/// Об одной заморозке пишут двое: видеокарта — что кадр опоздал, проигрыватель — что стояла вся программа. Человеку
/// рассказывают то, что объясняет.
#[test]
fn a_late_frame_inside_a_stumble_is_told_as_the_stumble() {
    let mut bench = Bench::new(quick(|settings| {
        // Вторая запись приходит после той, что закрепила фрагмент.
        settings.triggers.after = Duration::from_millis(300);
    }));
    bench.open_page();
    let frame = FrameId::new(7);
    bench
        .writer
        .event(&engine::LATE)
        .about(frame)
        .value(Value::duration(LATE_BY))
        .value(Value::duration(Duration::ZERO))
        .send();
    bench
        .writer
        .event(&engine::STUMBLED)
        .about(frame)
        .value(Value::duration(Duration::from_millis(350)))
        // «Стояла вся программа»: docs/core/events.md.
        .value(Value::code(5))
        .send();
    bench.wait_for_words("stumbled for 350 ms");
    let cause = Cause::Step {
        step: Step::EditorStood,
        is_certain: true,
    };
    assert_eq!(bench.incidents()[0].cause, cause);
}

#[test]
fn without_timings_the_page_says_how_to_learn_the_cause() {
    let mut bench = Bench::new(quick(|_| {}));
    bench.open_page();
    bench.late_frame(2);
    bench.wait_for_words("Timings were off, so the cause is not known");
    assert_eq!(bench.incidents()[0].cause, Cause::NeedsTimings);
}

#[test]
fn turning_remembering_off_stops_the_record_and_the_page_says_so() {
    let mut bench = Bench::new(quick(|_| {}));
    bench.open_page();
    flip(&mut bench.window, "Remember what happened");
    bench.wait_for_words("Nothing is kept in memory.");
    assert!(
        !bench
            .window
            .app()
            .workspace()
            .settings()
            .black_box
            .memory
            .enabled
    );
    bench.late_frame(3);
    // Собирающему потоку дают время ошибиться.
    thread::sleep(Duration::from_millis(500));
    bench.window.settle();
    assert_eq!(bench.incidents(), Vec::new());
    assert_eq!(bench.journal.last(Duration::from_secs(60)).len(), 0);
    assert!(shows(&mut bench.window, "Nothing has gone wrong"));
}

#[test]
fn a_choice_made_on_the_page_survives_a_restart_and_changes_what_is_recorded() {
    let home = TempDir::new("black-box-settings");
    let file = home.path().join("workspace.toml");
    let mut bench = Bench::new(quick(|_| {}));
    bench.window.app().workspace = Workspace::new(SettingsHome::at(file.clone()));
    bench.open_page();
    open_settings(&mut bench.window);
    press(&mut bench.window, "With timings");
    bench.window.app().workspace.flush();

    let read = WorkspaceStore::at(file).load().contents.settings;
    assert_eq!(read.black_box.detail(), Detail::Timings);
    // Перезапуск: новый ящик по прочитанному файлу называет причину, которую без длительностей не знал бы.
    let mut settings = read.black_box;
    settings.triggers.after = Duration::ZERO;
    let mut after = Bench::new(settings);
    after.late_frame(4);
    after.wait(
        "причина после перезапуска",
        |window| {
            matches!(
                incidents(window.app()).first().map(|one| one.cause),
                Some(Cause::Step { .. })
            )
        },
    );
}

#[test]
fn a_threshold_from_the_file_decides_what_counts_as_late() {
    let mut bench = Bench::new(quick(|settings| {
        settings.triggers.long_frame.over = Duration::from_secs(1);
    }));
    bench.late_frame(5);
    bench
        .writer
        .event(&engine::FAILED)
        .value(Value::code(6))
        .send();
    // Ошибка записана после кадра: увидев её, собиратель прочитал и кадр.
    bench.wait("ошибка в списке", |window| {
        !incidents(window.app()).is_empty()
    });
    let kinds: Vec<_> = bench.incidents().iter().map(|one| one.happening).collect();
    assert!(
        kinds
            .iter()
            .all(|happening| !matches!(happening, Happening::LateFrame { .. })),
        "{kinds:?}"
    );
}

#[test]
fn a_moment_can_be_kept_by_hand_and_forgotten() {
    let mut bench = Bench::new(quick(|_| {}));
    bench.open_page();
    bench.window.click("Keep the last minute");
    bench.wait_for_words("You kept this moment");
    bench.window.click("Forget");
    bench.wait("список пуст", |window| {
        shows(window, "Nothing has gone wrong")
    });
}

/// Диалог, который всегда называет один и тот же путь для отчёта.
struct ReportPicker(PathBuf);

impl FilePicker for ReportPicker {
    fn pick_report_to_save(&self, _: &Path) -> Option<PathBuf> {
        Some(self.0.clone())
    }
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
    fn pick_subtitles_to_save(&self, _: &Path) -> Option<PathBuf> {
        None
    }
}

#[test]
fn a_saved_report_reads_back_and_never_overwrites() {
    let home = TempDir::new("black-box-report");
    let target = home.path().join("report");
    let mut bench = Bench::new(quick(|settings| settings.set_detail(Detail::Timings)));
    let picker = ReportPicker(target.clone());
    bench
        .window
        .app()
        .attach_save_flow(Box::new(AtomicProjectWriter::new()), Box::new(picker));
    bench.open_page();
    bench.late_frame(6);
    bench.wait_for_words("eading the video file took long");
    bench.window.click("Save report…");
    bench.wait_for_words("What goes into the report");
    // Пока человек не назвал места, на диске нет ничего.
    assert!(!target.exists());
    press(&mut bench.window, "Choose where to save…");
    bench.wait("отчёт записан", |window| {
        let notice = window.app().state.last_notice.clone();
        notice.is_some_and(|notice| notice.starts_with("Report saved to"))
    });

    let mut package = Package::open(&Folders, &target).unwrap();
    let check = package.check().unwrap();
    assert!(check.is_whole(), "{check:?}");
    let facts = package.facts().to_vec();
    assert!(
        facts
            .iter()
            .any(|fact| fact.value == env!("CARGO_PKG_VERSION"))
    );
    // Ни имени материала, ни его пути в отчёте нет.
    assert!(!facts.iter().any(|fact| fact.value.contains("talk")));
    let (story, _) = package.story(NonZeroUsize::MAX).unwrap().unwrap();
    assert!(
        story
            .entries()
            .iter()
            .any(|entry| entry.name() == "playback.frame.late")
    );
    // Рядом с машинными частями — рассказ, который человек прочтёт без инструмента.
    let text = story_text(&target);
    for words in [
        "What happened: A frame came 130 ms late",
        "When: 20",
        "before this report was saved",
        "eading the video file took long",
        env!("CARGO_PKG_VERSION"),
    ] {
        assert!(text.contains(words), "нет «{words}» в:\n{text}");
    }
    assert!(!text.contains("talk"), "{text}");

    bench.window.click("Save report…");
    bench.wait_for_words("What goes into the report");
    press(&mut bench.window, "Choose where to save…");
    bench.wait("отказ перезаписать", |window| {
        let notice = window.app().state.last_notice.clone();
        notice.is_some_and(|notice| notice.contains("something is already there"))
    });
    // Выбранное не пропало: осталось назвать другое место.
    assert!(shows(&mut bench.window, "What goes into the report"));
    press(&mut bench.window, "Cancel");
    bench.wait("состав закрыт", |window| {
        !shows(window, "What goes into the report")
    });
}

/// Единственный текст в пакете.
fn story_text(package: &Path) -> String {
    let files = std::fs::read_dir(package).unwrap().flatten();
    let mut texts = files
        .map(|file| file.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "txt"));
    let text = texts.next().expect("рассказа в пакете нет");
    assert_eq!(texts.next(), None);
    std::fs::read_to_string(text).unwrap()
}

#[test]
fn a_stumble_is_listed_with_its_length_and_who_was_missing() {
    let mut bench = Bench::new(quick(|_| {}));
    bench.open_page();
    bench
        .writer
        .event(&engine::STUMBLED)
        .about(FrameId::new(9))
        .value(Value::duration(Duration::from_millis(350)))
        // 5 — разом молчали окно и звук, как при замершей программе.
        .value(Value::code(5))
        .send();
    bench.wait_for_words("Playback stumbled for 350 ms");
    bench.wait_for_words("The whole editor stood still");
}

#[test]
fn a_change_of_detail_that_needs_longer_memory_is_said_until_it_is_undone() {
    let mut bench = Bench::new(quick(|_| {}));
    bench.open_page();
    assert!(!shows(&mut bench.window, "after a restart"));
    open_settings(&mut bench.window);
    press(&mut bench.window, "With timings");
    bench.wait_for_words("after a restart");
    press(&mut bench.window, "Events");
    bench.wait("пометка снята", |window| {
        !shows(window, "after a restart")
    });
}

/// Сколько байт журнала лежит в папке.
fn bytes_in(folder: &Path) -> u64 {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
    files
        .filter_map(|file| file.metadata().ok())
        .map(|metadata| metadata.len())
        .sum()
}

#[test]
fn closing_the_editor_finishes_the_journal_on_disk_and_frees_the_folder() {
    let home = TempDir::new("black-box-stop");
    let folder = home.path().join("journal");
    let mut settings = quick(|settings| {
        settings.disk.enabled = true;
        settings.disk.folder = Some(folder.clone());
    });
    // Без остановки блок ушёл бы на диск только через час.
    settings.disk.flush_every = Duration::from_secs(3600);
    let mut bench = Bench::new(settings.clone());
    bench.late_frame(9);
    let before = bytes_in(&folder);
    bench.window.app().black_box.stop();
    assert!(bytes_in(&folder) > before, "остановка ничего не дописала");
    assert!(bench.window.app().black_box.status().is_none());
    let mut next = Bench::new(settings);
    next.late_frame(10);
    next.wait("папка свободна", |window| {
        let status = window.app().black_box.status();
        status.is_some_and(|status| status.disk.state == DiskState::Writing)
    });
}

#[test]
fn a_folder_taken_by_another_writer_is_said_on_the_page() {
    let home = TempDir::new("black-box-busy");
    let folder = home.path().join("journal");
    let on_disk = |settings: &mut BlackBoxSettings| {
        settings.disk.enabled = true;
        settings.disk.folder = Some(folder.clone());
    };
    let mut first = Bench::new(quick(on_disk));
    first.late_frame(7);
    first.wait("первый пишет", |window| {
        let status = window.app().black_box.status();
        status.is_some_and(|status| status.disk.used_bytes > 0)
    });
    let mut second = Bench::new(quick(on_disk));
    second.open_page();
    second.late_frame(8);
    second.wait("второй ждёт", |window| {
        let status = window.app().black_box.status();
        status.is_some_and(|status| status.disk.state == DiskState::FolderBusy)
    });
    second.wait_for_words("Another copy of the editor is writing to this folder");
}

#[test]
fn the_editor_starts_with_a_broken_or_absurd_settings_file() {
    let home = TempDir::new("black-box-broken");
    let read = |text: &str| {
        let file = home.path().join("workspace.toml");
        std::fs::write(&file, text).unwrap();
        WorkspaceStore::at(file).load().contents.settings
    };
    // Непонятный раздел: значения по умолчанию, память включена, диск нет.
    let broken = read("format_version = 1\n[black_box]\nnot_a_key = 1\n");
    assert_eq!(broken.black_box, BlackBoxSettings::default());

    // Нелепые числа прижаты, и страница об этом говорит.
    let mut absurd = BlackBoxSettings {
        keep_last_seconds: u32::MAX,
        ..Default::default()
    };
    absurd.memory.rings_bytes = 1;
    let mut bench = Bench::new(absurd);
    assert_eq!(
        bench
            .window
            .app()
            .workspace()
            .settings()
            .black_box
            .keep_last(),
        Duration::from_secs(3600)
    );
    bench.open_page();
    bench.wait_for_words("out of range");
    assert!(
        bench
            .window
            .app()
            .black_box
            .status()
            .unwrap()
            .memory
            .rings_bytes
            > 1
    );
}

/// Журнал всей программы и очередь к нему.
struct SharedJournal {
    journal: Recorder,
    _turn: MutexGuard<'static, ()>,
}

/// Проигрыватель и экспорт пишут только в этот журнал, и он один на процесс. Уровень подробности у него тоже один, а роли потоков у
/// проверок одинаковые, поэтому пользуются им по очереди: иначе соседка убавила бы записи на ходу или выдала свои за чужие.
fn shared_journal(settings: &BlackBoxSettings) -> SharedJournal {
    static TURN: Mutex<()> = Mutex::new(());
    let turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    if trace::installed().is_none() {
        let journal = Recorder::new(recorder_settings(settings).rings()).unwrap();
        // Свой журнал мог поставить кто-то ещё: тогда берётся он.
        let _already = trace::install(journal);
    }
    SharedJournal {
        journal: trace::installed().expect("общий журнал").clone(),
        _turn: turn,
    }
}

#[test]
fn the_frame_on_screen_leads_back_to_the_edit_that_drew_it() {
    let settings = BlackBoxSettings::default();
    let shared = shared_journal(&settings);
    let journal = shared.journal.clone();
    let ports = Ports {
        storages: Arc::new(Folders),
        signals: Vec::new(),
    };
    let (flight, _) =
        FlightRecorder::start(journal, settings.recorder(None), ports).expect("рекордер завёлся");
    let (gpu, mut output) =
        Gpu::with_headless_output(Size::new(16, 16), Validation::Strict).unwrap();
    let mut window = Window::new();
    let playback = EnginePlayback::new(gpu.clone(), Arc::new(|| {})).unwrap();
    window.app().playback.use_device(Box::new(playback));
    let project = Project::new(Default::default());
    window.app().replace_document(project, DocumentOrigin::New);
    let length = Time::try_from_secs_f64(4.0).unwrap();
    let range = TimeRange::new(Time::ZERO, length).unwrap();
    let spec = ClipSpec::shape(Shape::new(ShapeKind::Rectangle), range);
    window
        .app()
        .apply_command(EditorCommand::ConnectClip { spec });
    let revision = RevisionId::new(window.app().controller.revision().value());

    let deadline = Instant::now() + PATIENCE;
    let shown = loop {
        assert!(Instant::now() < deadline, "кадр правки не показан");
        window.harness.step();
        thread::sleep(Duration::from_millis(10));
        // Так же делает окно: забирает метку и отдаёт её картинке, которую показывает.
        let Some(trace) = window.app().take_frame_to_carry() else {
            continue;
        };
        // Чёрная картинка пустого монтажа номера не имеет.
        let Some(frame) = trace.frame else {
            continue;
        };
        let mut recorder = gpu.recorder().unwrap();
        let mut target = output.acquire().unwrap().unwrap();
        target.carry(trace);
        recorder.clear(target.texture(), [0.0, 0.0, 0.0, 1.0]);
        let presented = output.present(recorder, target, || {}).unwrap();
        assert!(matches!(presented, Presented::Accepted(_)), "{presented:?}");
        let story = flight.remembered(Duration::from_secs(60)).unwrap();
        if story.graph().origins(frame).contains(&Id::from(revision)) {
            break (frame, trace.plan.expect("у кадра есть план"));
        }
    };
    let story = flight.remembered(Duration::from_secs(60)).unwrap();
    let (frame, plan) = shown;
    let origins = story.graph().origins(frame);
    assert!(origins.contains(&Id::from(plan)), "{origins:?}");
    let is_presented = story
        .entries()
        .iter()
        .any(|entry| entry.name() == "card.present.sent" && entry.is_about(frame));
    assert!(is_presented, "показ кадра в окне не записан");
    // Та же дорога одним вопросом: от правки до очереди показа.
    let shown = ["card.present.passed", "card.present.accepted"];
    let most = NonZeroUsize::new(1000).unwrap();
    let chain = story.chain(revision.into(), &shown, most);
    let arrived = chain.arrivals.iter().find(|own| own.id.0 == frame.into());
    assert!(arrived.expect("кадр не дошёл до показа").after_ns > 0);
}

#[test]
fn a_failed_export_appears_in_the_list() {
    let shared = shared_journal(&BlackBoxSettings::default());
    let journal = shared.journal.clone();
    let mut window = Window::new();
    let settings = quick(|_| {}).recorder(None);
    window.app().black_box = BlackBox::on(journal, settings);
    let home = TempDir::new("black-box-export");
    window.app().gets_ready_to_export();
    window.settle();
    window.click_control("Export");
    let output = home.path().join("film.mp4");
    window.app().export_ui.set_output(&output);
    window.click_control("Export video");
    // Физика не посчиталась: ролика, где предметы повисли в воздухе, человек не получает и знает почему.
    let failure = RunEvent::Failed(HelperFailure::Engine(EngineRefusal::Physics));
    window.app().fake_exports.send(failure);
    wait(&mut window, "провал в списке", |window| {
        let listed = incidents(window.app());
        listed
            .iter()
            .any(|one| one.happening == Happening::ExportFailed)
    });
    // Журнал ведёт свой поток: о провале он мог узнать раньше, чем окно о нём сказало.
    let words = "Export of film.mp4 failed. The physics could not be calculated";
    wait(&mut window, "слова о провале", |window| {
        let told = window.app().state.last_notice.as_deref();
        told.is_some_and(|told| told.starts_with(words))
    });
}
