//! Хозяин настроек: одна дорога для всех, один файл на двоих и рассказ, который не заваливает клиентов.
use super::*;
use crate::{
    model::project::Project,
    session::{
        self, ClientSettings,
        project::{Lifetime, SafePlaces},
    },
    test_support::TempDir,
    workspace::{UiScale, store::FILE_NAME},
};
use document::file_lock::FileLock;
use protocol::{ClientId, EventBody, Request, RequestId, ServerMessage, Subscribe, Topic};
use std::{
    fs,
    sync::atomic::{AtomicUsize, Ordering},
};

/// Дольше этого ничего здесь не ждут: проверка обязана упасть, а не зависнуть.
const PATIENCE: Duration = Duration::from_secs(20);

const QUICK: Pace = Pace {
    written_after: Duration::from_millis(60),
    written_within: Duration::from_secs(3600),
    looks_every: Duration::from_millis(10),
    news_every: Duration::from_millis(40),
};

fn wait_for(what: &str, ready: impl Fn() -> bool) {
    let until = Instant::now() + PATIENCE;
    while !ready() {
        assert!(Instant::now() < until, "не дождались: {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn change(home: &SettingsHome, edit: impl FnOnce(&mut WorkspaceSettings)) -> Changed {
    home.change_as_owner(Cause::kernel(), &home.now(), edit)
}

/// Имена настроек, которые поменялись.
fn set(
    home: &SettingsHome,
    expected: Option<u64>,
    name: &str,
    value: Value,
) -> Result<Changed, NotSet> {
    let setting = registry::find(name).unwrap();
    let asks = Cause::client(ClientId(7));
    home.set(asks, expected, Wanted::Values, &[(setting, value)])
}

/// Ползунок под рукой: сотни шагов, а файл пишут один раз, когда рука остановилась.
#[test]
fn a_slider_writes_the_file_once() {
    let directory = TempDir::new("home-slider");
    let path = directory.file(FILE_NAME);
    let home = SettingsHome::load(WorkspaceStore::at(path.clone()), QUICK);
    let _keeper = SettingsKeeper::start(home.clone()).unwrap();
    for strength in 0..200 {
        change(&home, |own| own.noise.strength = strength % 100);
        std::thread::sleep(Duration::from_micros(500));
        assert!(!path.exists(), "рука ещё движется");
    }
    change(&home, |own| own.noise.strength = 77);
    wait_for("запись", || path.exists());
    let stamp = home.0.store.stamp();
    assert!(fs::read_to_string(&path).unwrap().contains("strength = 77"));
    std::thread::sleep(QUICK.written_after * 4);
    // Безопасная замена каждый раз ставит новый файл: тот же номер значит, что писали однажды.
    assert_eq!(home.0.store.stamp(), stamp);
}

/// Программа меняет настройки без остановки. Пауза, которой ждёт рука, не наступит никогда, а файл всё равно не отстаёт.
#[test]
fn changes_without_a_pause_reach_the_file_too() {
    let directory = TempDir::new("home-no-pause");
    let path = directory.file(FILE_NAME);
    let pace = Pace {
        written_after: Duration::from_secs(3600),
        written_within: Duration::from_millis(80),
        ..QUICK
    };
    let home = SettingsHome::load(WorkspaceStore::at(path.clone()), pace);
    let _keeper = SettingsKeeper::start(home.clone()).unwrap();
    let steps = AtomicUsize::new(0);
    wait_for("запись посреди перемен", || {
        let step = steps.fetch_add(1, Ordering::SeqCst);
        change(&home, |own| own.noise.strength = 1 + (step % 90) as u8);
        path.exists()
    });
    assert!(steps.load(Ordering::SeqCst) > 5);
}

#[test]
fn a_change_that_changes_nothing_touches_nothing() {
    let home = SettingsHome::in_memory();
    let before = home.seen();
    let told = change(&home, |own| {
        own.noise.strength = before.settings.noise.strength
    });
    assert_eq!((told.version, told.names.len()), (before.version, 0));
    assert!(Arc::ptr_eq(&home.now(), &before.settings));
    assert!(home.known().unwritten.is_empty());
}

/// Окно смотрело на вчерашнее, а чужая программа успела поменять соседнее поле того же раздела. Целы оба.
#[test]
fn a_page_that_hands_back_a_whole_section_changes_only_what_was_touched() {
    let home = SettingsHome::in_memory();
    let seen = home.now();
    set(&home, None, "noise.frames", 3.into()).unwrap();
    let mut page = seen.noise;
    page.strength = 12;
    home.change_as_owner(Cause::kernel(), &seen, |own| own.noise = page);
    assert_eq!(
        (home.now().noise.frames, home.now().noise.strength),
        (3, 12)
    );
}

#[test]
fn the_owner_gets_the_edge_instead_of_a_silly_number() {
    let home = SettingsHome::in_memory();
    change(&home, |own| {
        own.noise.strength = u8::MAX;
        own.proxies.heavy_percent = 0;
    });
    let now = home.now();
    assert_eq!((now.noise.strength, now.proxies.heavy_percent), (100, 5));
}

/// Версия растёт только от того, о чём рассказывают: по ней не узнать, что владелец трогал закрытое.
#[test]
fn closed_settings_leave_no_trace() {
    let home = SettingsHome::in_memory();
    let version = home.seen().version;
    let told = change(&home, |own| {
        own.door.web = true;
        own.black_box.disk.folder = Some("/secret".into());
    });
    assert_eq!((told.version, told.names), (version, Vec::new()));
    assert!(
        home.known()
            .news
            .due(Duration::ZERO, Instant::now())
            .is_none()
    );
    let told = change(&home, |own| {
        own.door.web = false;
        own.scale = UiScale::Percent125;
    });
    assert_eq!(
        (told.version, told.names),
        (version + 1, vec!["interface.scale"])
    );
}

/// Сторож прочитал файл, а окно, которое закрывают, успело записать своё. Прочитанное раньше не отменяет записанного.
#[test]
fn a_look_and_a_write_never_overlap() {
    let directory = TempDir::new("home-overlap");
    let path = directory.file(FILE_NAME);
    fs::write(&path, "# 0\nversion = 2\n").unwrap();
    let home = SettingsHome::load(WorkspaceStore::at(path.clone()), QUICK);
    std::thread::scope(|scope| {
        let looks = scope.spawn(|| {
            for step in 0..400 {
                // Соседняя программа тоже пишет, как положено, по очереди: иначе смотреть было бы не на что.
                if let Ok(_turn) = FileLock::take(&path) {
                    let text = fs::read_to_string(&path).unwrap();
                    let text = format!("# {step}\n{}", text.trim_start_matches(|it| it != '\n'));
                    crate::atomic_file::replace(&path, text.as_bytes()).unwrap();
                }
                home.look();
                home.look();
            }
        });
        for step in 0.. {
            if looks.is_finished() {
                break;
            }
            let strength = 1 + (step % 90) as u8;
            change(&home, |own| own.noise.strength = strength);
            home.write_now().unwrap();
            // Отменить записанное мог бы и взгляд, начатый раньше: ему дают договорить.
            std::thread::sleep(Duration::from_micros(200));
            assert_eq!(home.now().noise.strength, strength);
        }
    });
}

#[test]
fn an_old_version_stops_only_those_who_touch_the_same() {
    let home = SettingsHome::in_memory();
    let seen = home.seen().version;
    set(&home, Some(seen), "noise.strength", 10.into()).unwrap();
    // Чужая перемена этого же — отказ с именем, и ничего не поменялось.
    let moved_on = |home: &SettingsHome| {
        Err(NotSet::MovedOn {
            version: home.seen().version,
            names: vec!["noise.strength"],
        })
    };
    let refused = set(&home, Some(seen), "noise.strength", 20.into());
    assert_eq!(refused, moved_on(&home));
    assert_eq!(home.now().noise.strength, 10);
    // Другого никто не трогал.
    set(&home, Some(seen), "noise.frames", 3.into()).unwrap();
    let now = home.seen().version;
    set(&home, Some(now), "noise.strength", 20.into()).unwrap();
    // Номер из прошлого запуска, когда счёт был другим.
    let refused = set(&home, Some(900), "noise.strength", 30.into());
    assert_eq!(refused, moved_on(&home));
}

/// Два хозяина одного файла: окно и служба. Каждый меняет своё, и целы перемены обоих.
#[test]
fn two_programs_change_different_keys_and_keep_each_other() {
    let directory = TempDir::new("home-two");
    let path = directory.file(FILE_NAME);
    let open = || {
        let home = SettingsHome::load(WorkspaceStore::at(path.clone()), QUICK);
        (SettingsKeeper::start(home.clone()).unwrap(), home)
    };
    let ((one_keeper, one), (two_keeper, two)) = (open(), open());
    std::thread::scope(|scope| {
        scope.spawn(|| {
            for strength in 1..40 {
                change(&one, |own| own.noise.strength = strength);
                one.write_now().unwrap();
            }
        });
        scope.spawn(|| {
            for percent in 11..50 {
                change(&two, |own| own.proxies.heavy_percent = percent);
                two.write_now().unwrap();
            }
        });
    });
    for home in [&one, &two] {
        wait_for("чужая перемена", || {
            let now = home.now();
            (now.noise.strength, now.proxies.heavy_percent) == (39, 49)
        });
    }
    drop((one_keeper, two_keeper));
    let left = WorkspaceStore::at(path).load().contents.settings;
    assert_eq!((left.noise.strength, left.proxies.heavy_percent), (39, 49));
}

/// Файл поправили руками: перемена видна открытой программе, а незаписанное своё новее чужого.
#[test]
fn a_hand_made_edit_reaches_the_open_program() {
    let directory = TempDir::new("home-by-hand");
    let path = directory.file(FILE_NAME);
    let pace = Pace {
        // Своё не запишется, пока не попросят.
        written_after: Duration::from_secs(3600),
        ..QUICK
    };
    let home = SettingsHome::load(WorkspaceStore::at(path.clone()), pace);
    let calls = Arc::<AtomicUsize>::default();
    home.followed_by({
        let calls = calls.clone();
        move |_| {
            calls.fetch_add(1, Ordering::SeqCst);
        }
    });
    let keeper = SettingsKeeper::start(home.clone()).unwrap();
    change(&home, |own| own.noise.strength = 5);
    wait_for("звонок о своей перемене", || {
        calls.load(Ordering::SeqCst) == 1
    });
    let text = "version = 2\nscale = \"150\"\n[noise]\nstrength = 90\nframes = 3\n";
    fs::write(&path, text).unwrap();
    wait_for("чужая правка", || {
        home.now().scale == UiScale::Percent150
    });
    wait_for("звонок о чужой", || {
        calls.load(Ordering::SeqCst) == 2
    });
    assert_eq!((home.now().noise.strength, home.now().noise.frames), (5, 3));
    // Опечатка: прежнее значение остаётся, а о ключе говорят.
    fs::write(
        &path,
        "version = 2\nscale = \"150\"\n[noise]\nframes = \"семь\"\n",
    )
    .unwrap();
    wait_for("жалоба", || home.known().complaint.about.is_some());
    assert_eq!(home.now().noise.frames, 3);
    assert_eq!(home.now().scale, UiScale::Percent150);
    // Уходя, программа дописывает своё, даже когда сторожа уже нет.
    drop(keeper);
    assert_eq!(last_write(&home, &SafePlaces::default()), LastWrite::InFile);
    assert!(fs::read_to_string(&path).unwrap().contains("strength = 5"));
}

/// Рука ведёт ползунок: первую новость говорят сразу, остальные складывают.
#[test]
fn news_of_a_slider_is_told_a_few_times() {
    let mut news = News::default();
    let (every, start) = (Duration::from_millis(250), Instant::now());
    let mut told = Vec::new();
    // Полторы секунды движения, шаг каждые пять миллисекунд.
    for step in 0..300 {
        let now = start + Duration::from_millis(5 * step);
        news.add(&["noise.strength"], step + 1, Cause::client(ClientId(1)));
        if news.due(every, now).is_some_and(|due| due <= now) {
            told.push(news.take(now));
        }
    }
    assert_eq!(told.len(), 6);
    assert!(matches!(
        &told[0].1,
        EventBody::SettingsChanged { version: 1, .. }
    ));
    // Последнее слово дойдёт, хоть рука уже и стоит.
    let due = news.due(every, start + Duration::from_secs(9)).unwrap();
    let (cause, body) = news.take(due);
    assert_eq!(cause, Cause::client(ClientId(1)));
    let expected = EventBody::SettingsChanged {
        version: 300,
        names: vec!["noise.strength".to_owned()],
    };
    assert_eq!(body, expected);
    assert_eq!(news.due(every, due), None);
    // Меняли двое — новость ничья: приписать её одному значило бы солгать.
    news.add(&["noise.frames"], 301, Cause::client(ClientId(1)));
    news.add(&["noise.strength"], 302, Cause::client(ClientId(2)));
    assert_eq!(news.take(due).0, Cause::kernel());
}

/// Программа заканчивает: новых просьб не берут, а о том, что взяли, рассказывают сразу, хоть срок новости и не вышел.
#[test]
fn an_ending_program_refuses_and_tells_the_last_news() {
    let home = SettingsHome::in_memory();
    let project = Project::new(Default::default());
    let host = session::open(project, &ClientSettings::default(), Default::default()).unwrap();
    let link = session::connect_window(&host.session()).unwrap().link;
    let subscribe = Request::Subscribe(Subscribe {
        topics: vec![Topic::Settings],
        after: None,
    });
    let answer = host.session().handle(link, RequestId(1), subscribe);
    assert!(matches!(answer, ServerMessage::Subscribed { .. }));
    home.serve(&host);
    for strength in [30, 20] {
        set(&home, None, "noise.strength", strength.into()).unwrap();
    }
    home.stop_accepting();
    let told = host.session().read_events(link, 100).unwrap().events;
    let versions = told.iter().filter_map(|event| match event.body {
        EventBody::SettingsChanged { version, .. } => Some(version),
        _ => None,
    });
    // Сторожа здесь нет, и рассказать больше некому.
    assert_eq!(versions.collect::<Vec<_>>(), [3]);
    let refused = set(&home, None, "noise.strength", 10.into());
    assert_eq!(refused, Err(NotSet::Ending));
    assert_eq!(home.now().noise.strength, 20);
    // Окно могло и остаться.
    home.accept_again();
    set(&home, None, "noise.strength", 10.into()).unwrap();
    assert_eq!(home.now().noise.strength, 10);
}

fn last_write(home: &SettingsHome, places: &SafePlaces) -> LastWrite {
    let writing = LastWriting::begin(home, places.clone());
    writing.wait(&|| false).unwrap()
}

/// Папка настроек закрыта до самого конца. Несохранённое ложится в сторону и возвращается, кроме того, что файл за это время поменял сам.
#[cfg(unix)]
#[test]
fn what_the_file_did_not_take_comes_back_unless_the_file_is_newer() {
    let directory = TempDir::new("home-aside");
    let own = directory.file("own");
    fs::create_dir(&own).unwrap();
    let path = own.join(FILE_NAME);
    let close = |mode| {
        let rights = std::os::unix::fs::PermissionsExt::from_mode(mode);
        fs::set_permissions(&own, rights).unwrap();
    };
    let places = SafePlaces::within(&directory.file("personal"));
    fs::write(
        &path,
        "version = 2\nmatter_seconds = 7\n[noise]\nstrength = 40\n",
    )
    .unwrap();
    let open = || SettingsHome::load(WorkspaceStore::at(path.clone()), QUICK).bring_back(&places);
    let home = open();
    change(&home, |own| {
        own.noise.strength = 33;
        own.matter_seconds = 9.0;
        // Закрытое чужим программам — такая же перемена.
        own.door.web_port = 5555;
        own.motion_seconds = Some(2.0);
    });
    let memory = WindowMemory {
        mixer_visible: true,
        ..home.memory()
    };
    home.remember(&memory);
    close(0o500);
    let last = last_write(&home, &places);
    let LastWrite::Aside { note, lives, .. } = &last else {
        panic!("{last:?}");
    };
    assert_eq!(*lives, Lifetime::Lasting);
    let rights = fs::metadata(note).unwrap().permissions();
    let mode = std::os::unix::fs::PermissionsExt::mode(&rights);
    assert_eq!(mode & 0o777, 0o600, "записка — для одного хозяина");
    // Конец бывает и в два приёма: второй записки о том же не нужно.
    assert_eq!(last_write(&home, &places), last);
    assert_eq!(places.notes(".settings").len(), 1);
    close(0o700);

    // Человек поправил файл, пока программы не было.
    let by_hand = fs::read_to_string(&path).unwrap();
    fs::write(
        &path,
        by_hand.replace("matter_seconds = 7", "matter_seconds = 3"),
    )
    .unwrap();
    let next = open();
    let now = next.now();
    assert_eq!((now.noise.strength, now.door.web_port), (33, 5555));
    assert_eq!((now.matter_seconds, now.motion_seconds), (3.0, Some(2.0)));
    assert!(next.memory().mixer_visible);
    assert!(
        next.take_return() && !next.take_return(),
        "говорят один раз"
    );
    next.write_now().unwrap();
    assert!(
        places.notes(".settings").is_empty(),
        "записка своё отслужила"
    );
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.contains("matter_seconds = 3"), "{text}");
    assert!(text.contains("strength = 33"), "{text}");
    assert!(!open().take_return());
}

/// Файл сломан и при следующем запуске: записка ждёт, пока его починят. Записок другого файла не трогают вовсе.
#[test]
fn the_note_waits_for_a_file_that_can_be_read() {
    let directory = TempDir::new("home-aside-damaged");
    let path = directory.file(FILE_NAME);
    let places = SafePlaces::within(&directory.file("personal"));
    let open = |path: &PathBuf| {
        SettingsHome::load(WorkspaceStore::at(path.clone()), QUICK).bring_back(&places)
    };
    fs::write(&path, "version = 2\n").unwrap();
    let home = open(&path);
    change(&home, |own| own.noise.strength = 33);
    fs::write(&path, "version = 2\n[noise\n").unwrap();
    assert!(matches!(
        last_write(&home, &places),
        LastWrite::Aside { .. }
    ));

    let usual = WorkspaceSettings::default().noise.strength;
    assert_eq!(open(&path).now().noise.strength, usual);
    let other = directory.file("other.toml");
    assert_eq!(open(&other).now().noise.strength, usual);
    assert_eq!(places.notes(".settings").len(), 1);
    fs::write(&path, "version = 2\n").unwrap();
    assert_eq!(open(&path).now().noise.strength, 33);
}

/// Некуда положить и записку: об этом говорят прямо, а не молчат.
#[test]
fn a_change_with_no_place_at_all_is_named_lost() {
    let directory = TempDir::new("home-nowhere");
    let path = directory.file(FILE_NAME);
    fs::write(&path, "version = 2\n[noise\n").unwrap();
    let home = SettingsHome::load(WorkspaceStore::at(path), QUICK);
    change(&home, |own| own.noise.strength = 33);
    let last = last_write(&home, &SafePlaces::default());
    let LastWrite::Nowhere { why } = &last else {
        panic!("{last:?}");
    };
    assert!(matches!(why, WorkspaceError::Malformed { .. }));
    let text = crate::workspace::words::last_write_text(&last).unwrap();
    assert!(
        text.contains("mistake on line 2") && text.contains("lost"),
        "{text}"
    );
}

/// Сброс забывает сам выбор: ключ уходит из файла, даже если стояло в нём исходное значение.
#[test]
fn a_reset_takes_the_key_out_of_the_file() {
    let directory = TempDir::new("home-reset");
    let path = directory.file(FILE_NAME);
    let usual = WorkspaceSettings::default().noise;
    let text = format!(
        "version = 2\n[noise]\n# тихо\nstrength = 40\nframes = {}\n",
        usual.frames
    );
    fs::write(&path, text).unwrap();
    let home = SettingsHome::load(WorkspaceStore::at(path.clone()), QUICK);
    let named = ["noise.strength", "noise.frames"].map(|name| {
        let setting = registry::find(name).unwrap();
        (setting, setting.usual().clone())
    });
    let changed = home.set(Cause::kernel(), None, Wanted::Reset, &named);
    assert_eq!(changed.unwrap().names, ["noise.strength"]);
    home.write_now().unwrap();
    let text = fs::read_to_string(&path).unwrap();
    assert!(
        !text.contains("strength =") && !text.contains("frames ="),
        "{text}"
    );
    assert!(text.contains("# тихо"), "{text}");
}

/// Файл переписали на месте, и вышел он той же длины с тем же временем: так поступает копирование с сохранением времени. Он всё
/// равно другой.
#[cfg(unix)]
#[test]
fn a_file_of_the_same_length_and_time_is_still_noticed() {
    let directory = TempDir::new("home-same-look");
    let path = directory.file(FILE_NAME);
    fs::write(&path, "version = 2\n[noise]\nstrength = 40\n").unwrap();
    let home = SettingsHome::load(WorkspaceStore::at(path.clone()), QUICK);
    let written_at = fs::metadata(&path).unwrap().modified().unwrap();
    std::thread::sleep(Duration::from_millis(5));
    fs::write(&path, "version = 2\n[noise]\nstrength = 41\n").unwrap();
    let file = fs::File::options().write(true).open(&path).unwrap();
    file.set_modified(written_at).unwrap();
    home.look();
    home.look();
    assert_eq!(home.now().noise.strength, 41);
}

/// Диск не отвечает вовсе: на месте файла канал, открыть который нельзя, пока в него никто не пишет. Ждут его до срока, а перемены
/// ложатся в сторону.
#[cfg(unix)]
#[test]
fn a_disk_that_never_answers_is_not_waited_for() {
    let directory = TempDir::new("home-hung-disk");
    let path = directory.file(FILE_NAME);
    let places = SafePlaces::within(&directory.file("personal"));
    let home = SettingsHome::load(WorkspaceStore::at(path.clone()), QUICK);
    change(&home, |own| own.noise.strength = 33);
    let made = std::process::Command::new("mkfifo").arg(&path).status();
    assert!(made.unwrap().success());
    let began = Instant::now();
    let last = LastWriting::begin(&home, places.clone()).wait(&|| false);
    let waited = began.elapsed();
    let Some(LastWrite::Aside { why, .. }) = last else {
        panic!("{last:?}");
    };
    let WorkspaceError::Write { kind, .. } = why else {
        panic!("{why:?}");
    };
    assert_eq!(kind, std::io::ErrorKind::TimedOut);
    assert!(waited < Duration::from_secs(5), "{waited:?}");
    // Просят поторопиться — ждут куда меньше.
    let began = Instant::now();
    LastWriting::begin(&home, places).wait(&|| true).unwrap();
    let waited = began.elapsed();
    assert!(waited < Duration::from_secs(2), "{waited:?}");
}
