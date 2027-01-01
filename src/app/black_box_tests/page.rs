//! Страница «Diagnostics»: первый взгляд прост, а всё, что она умеет, лежит за явным шагом и на самом деле меняет запись.
use super::*;
use crate::black_box::Opened;
use egui::{Event, Vec2};
use recorder::{CapturePoint, TriggerKind, WhenFull};
use trace::{Level, OperationId};

/// Те же метки, что пишет ядро: оно их наружу не отдаёт.
static RECEIVED: Label = Label::new(Subsystem::Commands, Level::Telemetry, "commands.received");
static APPLIED: Label = Label::new(Subsystem::Commands, Level::Events, "commands.applied");

fn settings(bench: &mut Bench) -> BlackBoxSettings {
    bench.window.app().workspace().settings().black_box.clone()
}

/// Раскрывает настройки и нужную их часть.
fn open_part(bench: &mut Bench, part: &str) {
    open_settings(&mut bench.window);
    press(&mut bench.window, part);
}

/// Выбирает из списка с таким именем.
fn choose(bench: &mut Bench, list: &str, choice: &str) {
    press(&mut bench.window, list);
    bench.window.click_control(choice);
}

/// Печатает число в поле, как человек.
fn enter(bench: &mut Bench, field: &str, number: &str) {
    press(&mut bench.window, field);
    let both = Modifiers::CTRL | Modifiers::COMMAND;
    bench.window.press(both, Key::A);
    let typed = Event::Text(number.to_owned());
    bench.window.harness.event(typed);
    bench.window.settle();
    bench.window.press(Modifiers::NONE, Key::Enter);
}

fn turn(bench: &mut Bench, label: &str) {
    let switch = bench
        .window
        .harness
        .get_by_role_and_label(Role::CheckBox, label);
    switch.scroll_to_me();
    bench.window.settle();
    flip(&mut bench.window, label);
}

/// Новичок видит выключатели, цену и беды. Уровней, квот и захвата рядом нет, пока он не попросит.
#[test]
fn the_first_look_is_simple_and_the_rest_waits_behind_one_step() {
    let mut bench = Bench::new(quick(|_| {}));
    bench.open_page();
    bench.wait_for_words("records a second");
    let hidden = [
        "Details",
        "Part by part",
        "Use up to",
        "Compression",
        "A late frame",
        "Take it apart now",
        "Reset recording settings",
    ];
    for words in hidden {
        assert!(
            !shows(&mut bench.window, words),
            "«{words}» на первом взгляде"
        );
    }
    open_settings(&mut bench.window);
    assert!(shows(&mut bench.window, "Part by part"));
    assert!(shows(&mut bench.window, "Reset recording settings"));
}

/// Память сгорает вместе с программой, и об этом сказано там, где выбирают.
#[test]
fn memory_only_says_that_nothing_survives_a_crash() {
    let home = TempDir::new("black-box-page-disk");
    let mut bench = Bench::new(quick(|own| {
        own.disk.folder = Some(home.path().join("journal"));
    }));
    bench.open_page();
    bench.wait_for_words("nothing of this is left");
    flip(&mut bench.window, "Keep on disk too");
    assert!(!shows(&mut bench.window, "nothing of this is left"));
    assert!(shows(&mut bench.window, "Survives a crash of the editor"));
}

/// Уровень ставят одной подсистеме одного приёмника, и пишется после этого действительно другое.
#[test]
fn a_part_told_to_be_silent_leaves_no_records() {
    let mut bench = Bench::new(quick(|_| {}));
    bench.open_page();
    open_part(&mut bench, "Part by part");
    choose(&mut bench, "Playback, Memory: Events", "Nothing");
    let levels = settings(&mut bench).memory.levels;
    assert_eq!(levels.of(Subsystem::Playback), Level::Off);
    assert_eq!(levels.of(Subsystem::Card), Level::Events);
    let on_disk = settings(&mut bench).disk.levels;
    assert_eq!(on_disk.of(Subsystem::Playback), Level::Events);
    bench.late_frame(41);
    // Соседняя подсистема пишет: собиратель до записей дошёл, а кадра среди них нет.
    bench
        .writer
        .event(&engine::CARD_LOST)
        .value(Value::code(1))
        .send();
    bench.wait("потеря карты в списке", |window| {
        !incidents(window.app()).is_empty()
    });
    let names = bench.journal.last(Duration::from_secs(60));
    let names: Vec<_> = names.records().map(|record| record.label.name()).collect();
    assert!(!names.contains(&engine::LATE.name()), "{names:?}");
    assert!(names.contains(&engine::CARD_LOST.name()), "{names:?}");

    choose(&mut bench, "Every part, Memory: Different", "With timings");
    let levels = settings(&mut bench).memory.levels;
    assert_eq!(levels.of(Subsystem::Playback), Level::Telemetry);
}

#[test]
fn a_problem_the_person_does_not_care_about_is_not_kept() {
    let mut bench = Bench::new(quick(|_| {}));
    bench.open_page();
    open_part(&mut bench, "Problems and kept moments");
    turn(&mut bench, "A late frame");
    assert!(!settings(&mut bench).triggers.long_frame.enabled);
    bench.late_frame(42);
    bench
        .writer
        .event(&engine::FAILED)
        .value(Value::code(6))
        .send();
    // Собиратель прочёл и кадр, раз дошёл до ошибки, записанной после него.
    bench.wait("в списке одна ошибка", |window| {
        let listed = incidents(window.app());
        let kinds: Vec<_> = listed.iter().map(|one| one.happening).collect();
        kinds == [Happening::FrameFailed]
    });
    press(&mut bench.window, "Skip the new one");
    assert_eq!(settings(&mut bench).triggers.when_full, WhenFull::KeepAll);
}

/// Порог видеопамяти — настоящий: пока его не понизили, девять десятых не беда.
#[test]
fn the_share_of_video_memory_from_the_page_decides_what_is_trouble() {
    let mut bench = Bench::new(quick(|_| {}));
    let fill = |bench: &Bench| {
        let mut filled = bench.writer.event(&gpu::journal::FILLED);
        filled.value(Value::ratio(0.9)).send();
    };
    fill(&bench);
    bench.open_page();
    open_part(&mut bench, "Problems and kept moments");
    enter(&mut bench, "Memory taken: 95%", "85");
    let over = settings(&mut bench).triggers.memory_shortage.over_percent;
    assert_eq!(over, 85);
    fill(&bench);
    bench.wait_for_words("Video memory was 90% full");
    assert_eq!(bench.incidents().len(), 1, "первая запись бедой не была");
}

/// Число из поля доходит до рекордера, а нелепое встаёт на край.
#[test]
fn numbers_reach_the_recorder_and_stop_at_their_limits() {
    let mut bench = Bench::new(quick(|_| {}));
    bench.open_page();
    open_part(&mut bench, "Problems and kept moments");
    enter(&mut bench, "Seconds before a problem: 30 s", "12");
    assert_eq!(
        settings(&mut bench).triggers.before,
        Duration::from_secs(12)
    );
    enter(&mut bench, "Seconds before a problem: 12 s", "999999");
    let longest = Duration::from_secs(3600);
    assert_eq!(settings(&mut bench).triggers.before, longest);
    enter(&mut bench, "Late by at least: 100 ms", "250");
    let over = settings(&mut bench).triggers.long_frame.over;
    assert_eq!(over, Duration::from_millis(250));
    press(&mut bench.window, "Disk");
    enter(&mut bench, "Compression: 1", "9");
    enter(&mut bench, "New file by size: 16 MB", "2");
    let disk = settings(&mut bench).disk;
    assert_eq!((disk.compression, disk.segment_bytes), (9, 2 << 20));
    press(&mut bench.window, "1 hour");
    let stop_after = settings(&mut bench).disk.stop_after;
    assert_eq!(stop_after, Some(Duration::from_secs(3600)));
}

#[test]
fn old_records_leave_the_disk_when_asked() {
    let home = TempDir::new("black-box-clear");
    let folder = home.path().join("journal");
    let on_disk = quick(|own| {
        own.disk.enabled = true;
        own.disk.folder = Some(folder.clone());
        own.disk.flush_every = Duration::from_millis(20);
    });
    // Прошлый запуск оставил свой файл.
    let mut former = Bench::new(on_disk.clone());
    former.late_frame(43);
    former.window.app().black_box.stop();
    let files = |folder: &Path| -> Vec<PathBuf> {
        let files = std::fs::read_dir(folder).unwrap().flatten();
        files.map(|file| file.path()).collect()
    };
    let old = files(&folder);
    assert!(!old.is_empty());
    let mut bench = Bench::new(on_disk);
    bench.late_frame(44);
    bench.wait("новый файл", |_| files(&folder).len() > old.len());
    bench.open_page();
    // Строка о беде ещё появится и сдвинет раздел под ней: сначала дожидаются её.
    bench.wait_for_words("A frame came 130 ms late");
    open_part(&mut bench, "Disk");
    press(&mut bench.window, "Delete old records");
    bench.wait("старое стёрто", |_| {
        let left = files(&folder);
        !left.is_empty() && old.iter().all(|file| !left.contains(file) || is_lock(file))
    });
    let notice = bench.window.app().state.last_notice.clone();
    assert_eq!(notice.as_deref(), Some("Old records are being deleted"));
}

const KEPT_EARLIER: &str = "Kept before the editor was restarted";

fn files_with(folder: &Path, ending: &str) -> Vec<PathBuf> {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let files = files.map(|file| file.path());
    let is_own = |own: &PathBuf| own.extension().is_some_and(|own| own == ending);
    files.filter(is_own).collect()
}

/// Пишет то, что бедой не считается, и ждёт, пока это ляжет на диск.
fn write_to_disk(bench: &mut Bench) {
    let written = |window: &mut Window| {
        let status = window.app().black_box.status().unwrap();
        status.disk.written_records
    };
    let before = written(&mut bench.window);
    let mut ordered = bench.writer.event(&engine::ORDERED);
    ordered.about(FrameId::new(48)).send();
    bench.wait("запись на диске", |window| {
        written(window) > before
    });
}

/// Человек сберёг момент и перезапустил редактор. Рядом — файлы, в которых тот момент лежит.
fn restarted_with_a_kept_moment(folder: &Path) -> (Bench, Vec<PathBuf>) {
    let on_disk = quick(|own| {
        own.disk.enabled = true;
        own.disk.folder = Some(folder.to_owned());
        own.disk.flush_every = Duration::from_millis(20);
    });
    let mut former = Bench::new(on_disk.clone());
    write_to_disk(&mut former);
    former.open_page();
    former.window.click("Keep the last minute");
    former.wait("отметка на диске", |_| {
        !files_with(folder, "fckept").is_empty()
    });
    former.wait_for_words("You kept this moment");
    let is_earlier = shows(&mut former.window, KEPT_EARLIER);
    assert!(!is_earlier, "этот запуск ещё идёт");
    former.window.app().black_box.stop();
    let old = files_with(folder, "fcjournal");
    assert!(!old.is_empty());
    let mut bench = Bench::new(on_disk);
    write_to_disk(&mut bench);
    bench.open_page();
    bench.wait_for_words(KEPT_EARLIER);
    (bench, old)
}

/// Сбережённое в прошлый запуск видно и в этом: уборка его не трогает, а «Forget» отпускает.
#[test]
fn a_moment_kept_before_a_restart_is_listed_and_can_be_forgotten() {
    let home = TempDir::new("black-box-kept");
    let folder = home.path().join("journal");
    let (mut bench, old) = restarted_with_a_kept_moment(&folder);
    assert!(shows(&mut bench.window, "You kept this moment"));
    open_part(&mut bench, "Disk");
    press(&mut bench.window, "Delete old records");
    // Следующая запись легла после уборки: поток диска просьбу уже исполнил.
    write_to_disk(&mut bench);
    assert!(old.iter().all(|file| file.exists()), "сбережённое стёрли");
    press(&mut bench.window, "Forget");
    bench.wait("отпущено", |window| !shows(window, KEPT_EARLIER));
    assert_eq!(files_with(&folder, "fckept"), Vec::<PathBuf>::new());
}

/// Отметку рядом с записью поставить не вышло: её место занято папкой. На карточке момента об этом сказано, а когда отметка встала, слова
/// уходят.
#[test]
fn a_moment_that_cannot_be_protected_says_so() {
    const UNMARKED: &str = "could not be protected on the disk";
    let home = TempDir::new("black-box-unmarked");
    let folder = home.path().join("journal");
    let mut bench = Bench::new(quick(|own| {
        own.disk.enabled = true;
        own.disk.folder = Some(folder.clone());
        own.disk.flush_every = Duration::from_millis(20);
    }));
    write_to_disk(&mut bench);
    let journal = files_with(&folder, "fcjournal").remove(0);
    let name = journal.file_stem().unwrap().to_str().unwrap();
    let (launch, _) = name.rsplit_once('-').unwrap();
    let occupied = folder.join(format!("{launch}-000001.fckept"));
    std::fs::create_dir(&occupied).unwrap();
    bench.open_page();
    bench.window.click("Keep the last minute");
    bench.wait_for_words("You kept this moment");
    bench.wait_for_words(UNMARKED);
    std::fs::remove_dir(&occupied).unwrap();
    write_to_disk(&mut bench);
    bench.wait("отметка встала", |window| {
        !shows(window, UNMARKED)
    });
    assert!(occupied.is_file());
}

/// Замок папки — не запись: он остаётся за тем, кто пишет.
fn is_lock(file: &Path) -> bool {
    file.metadata().is_ok_and(|metadata| metadata.len() == 0)
}

#[test]
fn reset_brings_everything_back_as_it_came() {
    let mut bench = Bench::new(quick(|own| {
        own.keep_last_seconds = 600;
        own.set_detail(Detail::Timings);
        own.captures.enabled = true;
        own.captures.on_trouble = [TriggerKind::Error].into();
    }));
    bench.open_page();
    open_settings(&mut bench.window);
    press(&mut bench.window, "Reset recording settings");
    assert_eq!(settings(&mut bench), BlackBoxSettings::default());
    assert!(!bench.window.app().black_box.captures().status().is_ready);
}

/// Глубокая запись видна в любом месте окна, и знак ведёт туда, где её убавляют.
#[test]
fn deep_recording_is_seen_from_anywhere() {
    const SIGN: &str = "Deep recording";
    let mut bench = Bench::new(quick(|_| {}));
    bench.window.settle();
    assert!(!shows(&mut bench.window, SIGN));
    bench.open_page();
    open_part(&mut bench, "Pictures and sound from the inside");
    turn(&mut bench, "Keep the last frames ready");
    bench.window.press(Modifiers::NONE, Key::Escape);
    assert!(!bench.window.app().state.settings.is_open());
    bench.wait_for_words(SIGN);
    bench.window.app().state.settings.page = SettingsPage::General;
    bench.window.click(SIGN);
    let page = &bench.window.app().state.settings;
    assert!(page.is_open() && page.page == SettingsPage::Diagnostics);
    // Раздел помнит, что его раскрывали.
    turn(&mut bench, "Keep the last frames ready");
    bench.window.press(Modifiers::NONE, Key::Escape);
    assert!(!shows(&mut bench.window, SIGN));
}

/// От кадра видно и просьбу, из-за которой он нарисован, и работу, на которую ушло время.
#[test]
fn an_opened_problem_shows_the_way_from_the_request_to_the_screen() {
    let mut bench = Bench::new(quick(|own| own.set_detail(Detail::Timings)));
    let revision = RevisionId::new(5);
    let frame = FrameId::new(45);
    bench
        .writer
        .event(&RECEIVED)
        .about(OperationId::new(3))
        .send();
    bench
        .writer
        .event(&APPLIED)
        .about(revision)
        .caused_by(OperationId::new(3))
        .value(Value::count(1))
        .send();
    bench
        .writer
        .event(&engine::ORDERED)
        .about(frame)
        .caused_by(revision)
        .value(Value::count(0))
        .send();
    bench.open_page();
    bench.late_frame(45);
    bench.wait_for_words("A frame came 130 ms late");
    bench.window.click("Show details");
    bench.wait_for_words("What led to it");
    for words in [
        "Where the time went",
        "Reading the video file took long",
        "A change was asked for",
        "The project got a new version",
        "How it ended",
        // Показа в записях нет, и страница этого не придумывает.
        "do not show it reaching the screen",
    ] {
        assert!(shows(&mut bench.window, words), "нет «{words}»");
    }
    press(&mut bench.window, "Hide details");
    assert!(!shows(&mut bench.window, "What led to it"));
}

#[test]
fn a_problem_without_timings_offers_to_record_them() {
    let mut bench = Bench::new(quick(|_| {}));
    bench.open_page();
    bench.late_frame(46);
    bench.wait_for_words("A frame came 130 ms late");
    bench.window.click("Show details");
    bench.wait_for_words("what took the time is not known");
    press(&mut bench.window, "Record timings from now on");
    assert_eq!(settings(&mut bench).detail(), Detail::Timings);
    bench.wait_for_words("the next problem will tell more");
}

/// Забытое происшествие закрывается само, а момент, сбережённый рукой, честно говорит, что идти не за чем.
#[test]
fn a_moment_kept_by_hand_has_nothing_to_follow() {
    let mut bench = Bench::new(quick(|_| {}));
    bench.open_page();
    bench.keep_the_last_minute();
    bench.window.click("Show details");
    bench.wait_for_words("Nothing single stands behind this moment");
    bench.window.click("Forget");
    bench.wait_for_words("Nothing has gone wrong");
    let opened: Option<&(_, Opened)> = bench.window.app().black_box.opened();
    assert_eq!(opened, None);
}

/// Точки съёмки выбирают галочками: снимут только их.
#[test]
fn the_points_of_a_capture_are_ticked_by_hand() {
    let mut bench = Bench::new(quick(|_| {}));
    bench.open_page();
    open_part(&mut bench, "Pictures and sound from the inside");
    turn(&mut bench, "Masks");
    turn(&mut bench, "Each clip after its effects and color");
    turn(&mut bench, "Any error");
    let own = settings(&mut bench).captures;
    assert_eq!(own.points, [CapturePoint::Frame, CapturePoint::Mask].into());
    assert_eq!(own.on_trouble, [TriggerKind::Error].into());
}

/// Страница по частям: смотрит человек.
#[test]
#[ignore = "пишет картинки в FASTICREATOR_GALLERY"]
fn diagnostics_gallery() {
    let folder = std::env::var("FASTICREATOR_GALLERY").expect("папка для картинок");
    let folder = PathBuf::from(folder);
    let home = TempDir::new("black-box-gallery");
    let mut bench = Bench::new(quick(|own| own.set_detail(Detail::Timings)));
    let host = bench.window.app().controller.host().clone();
    bench.window.app().black_box.watch_project(&host);
    let picker = Box::new(ReportPicker(home.path().join("report")));
    let writer = Box::new(AtomicProjectWriter::new());
    bench.window.app().attach_save_flow(writer, picker);
    bench.window.harness.set_size(Vec2::new(1360.0, 780.0));
    let request = OperationId::new(3);
    let (revision, frame) = (RevisionId::new(5), FrameId::new(45));
    bench.writer.event(&RECEIVED).about(request).send();
    let mut applied = bench.writer.event(&APPLIED);
    applied.about(revision).caused_by(request).send();
    let mut ordered = bench.writer.event(&engine::ORDERED);
    ordered.about(frame).caused_by(revision).send();
    bench.open_page();
    bench.late_frame(45);
    bench.wait_for_words("A frame came 130 ms late");
    bench.wait_for_words("records a second,");
    let shoot = |bench: &mut Bench, name: &str| {
        // Прокрутка едет плавно: ждут, пока остановится.
        for _ in 0..40 {
            bench.window.harness.step();
        }
        let picture = bench.window.harness.render().unwrap();
        let name = format!("diagnostics-{name}.png");
        picture.save(folder.join(name)).unwrap();
    };
    shoot(&mut bench, "1-first-look");
    bench.window.click("Show details");
    bench.wait_for_words("What led to it");
    shoot(&mut bench, "2-problem");
    let whole = bench.window.harness.get_by_label("How it ended");
    whole.scroll_to_me();
    shoot(&mut bench, "3-problem-end");
    press(&mut bench.window, "Hide details");
    press(&mut bench.window, "Save report…");
    bench.wait_for_words("What goes into the report");
    shoot(&mut bench, "4-report");
    press(&mut bench.window, "Cancel");
    open_settings(&mut bench.window);
    // Раздел длиннее окна: рядом с заголовком — подпись, до которой докручивают.
    let parts = [
        ("Part by part", "Connected programs"),
        ("Memory", "Reset recording settings"),
        ("Disk", "Compression"),
        ("Problems and kept moments", "The button keeps the last"),
        ("Pictures and sound from the inside", "What to take"),
        ("Pictures and sound from the inside", "All of it up to"),
        ("Reports", "Reset recording settings"),
    ];
    for (number, (part, down_to)) in parts.into_iter().enumerate() {
        press_part(&mut bench, part);
        let mut nodes = bench.window.harness.get_all_by_label(down_to);
        nodes.next().unwrap().scroll_to_me();
        drop(nodes);
        shoot(&mut bench, &format!("5-settings-{}", number + 1));
        press_part(&mut bench, part);
    }
    turn_on_ready_frames(&mut bench);
    bench.window.press(Modifiers::NONE, Key::Escape);
    shoot(&mut bench, "6-sign-in-the-window");
    let (mut bench, ..) = captures::with_everything_taken(&home.path().join("captured"));
    bench.window.harness.set_size(Vec2::new(1360.0, 780.0));
    bench.open_page();
    bench.window.click("Save report\u{2026}");
    bench.wait_for_words("What goes into the report");
    let words = "Shows something of your work or files";
    bench.window.harness.get_by_label(words).scroll_to_me();
    shoot(&mut bench, "7-captured-report");
    let (mut bench, _) = restarted_with_a_kept_moment(&home.path().join("journal"));
    bench.window.harness.set_size(Vec2::new(1360.0, 780.0));
    bench.late_frame(50);
    bench.wait_for_words("A frame came 130 ms late");
    shoot(&mut bench, "8-kept-earlier");
}

/// Заголовок раздела: у таблицы уровней есть столбцы с такими же именами.
fn press_part(bench: &mut Bench, part: &str) {
    let find = |window: &Window, act: fn(&egui_kittest::Node<'_>)| {
        let mut nodes = window.harness.get_all_by_label(part);
        act(&nodes.next().unwrap());
    };
    find(&bench.window, |node| node.scroll_to_me());
    bench.window.settle();
    find(&bench.window, |node| node.click());
    bench.window.settle();
}

/// Снимок изнутри человек берёт и сам, не дожидаясь беды. Видеокарты здесь нет, поэтому просьба доходит до неё и кончается отказом.
#[test]
fn a_frame_is_taken_apart_when_asked() {
    let mut bench = Bench::new(quick(|_| {}));
    bench.open_page();
    open_settings(&mut bench.window);
    press_part(&mut bench, "Pictures and sound from the inside");
    let asked = |window: &mut Window| {
        let status = window.app().black_box.captures().status();
        status.taking as u64 + status.refused
    };
    assert_eq!(asked(&mut bench.window), 0);
    press(&mut bench.window, "Take it apart now");
    bench.wait("просьба дошла", |window| asked(window) > 0);
}

fn turn_on_ready_frames(bench: &mut Bench) {
    press_part(bench, "Pictures and sound from the inside");
    turn(bench, "Keep the last frames ready");
}
