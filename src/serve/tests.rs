//! Последние мгновения службы: работа доходит до файла или ложится в стороне, что бы ни случилось с диском, с чужой записью и
//! с самими сигналами.
use super::{
    NO_CHANNELS, channels,
    following::lock,
    service::{Hands, Service, near_known_projects},
};
use crate::{
    black_box::BlackBox,
    effect_trial::fake::FakeJudge,
    ending::{Ending, Stop},
    engine::{
        mask_making::fake::FakeMaskMaking, models::fake::FakeModels, ports::exports::OwnerReads,
    },
    export::{RunEvent, fake::FakeRunner},
    model::{
        fixtures::{Fixture, FixtureId},
        project::{ClipSpec, Project, TrackKind},
        time::{Time, TimeRange},
    },
    project_file::{
        AtomicProjectWriter, Over, ProjectWriter, WriteError, load_document, save_document,
    },
    session::{
        ClientSettings,
        door::{Access, DoorAction, DoorAnswer, DoorSettings, Level, Profile},
        project::{Lifetime, ProjectHome, SafePlaces},
        services::{ahead::Makers, objects::ObjectMeans},
        works::fake::{self, examine_by_name, judging, makers},
    },
    shelves::ShelvesHome,
    test_support::{DirectEdits, TempDir},
    workspace::SettingsHome,
};
use channel::LocalChannel;
use client::{
    Client, Entrance, Error, Local, Settings,
    protocol::{Decision, MakeVariant, Place, Receipt, Revision, Value, VariantId},
};
use futures_util::stream;
use kernel::Cause;
use protocol::{ConnectorId, Right};
use serde_json::json;
use std::{
    io,
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant, SystemTime},
};

/// Службы редактора глазами программы за каналом.
#[path = "works_tests.rs"]
mod works;

/// Дольше этого ничего здесь не ждут: проверка обязана упасть, а не зависнуть.
const PATIENCE: Duration = Duration::from_secs(60);

/// Диск, который завис на записи и ждёт, пока его отпустят.
#[derive(Default)]
struct StuckDisk {
    state: Mutex<Disk>,
    moved: Condvar,
}

#[derive(Default)]
struct Disk {
    is_reached: bool,
    is_free: bool,
}

impl StuckDisk {
    fn change(&self, how: impl FnOnce(&mut Disk)) {
        how(&mut self.state.lock().unwrap_or_else(PoisonError::into_inner));
        self.moved.notify_all();
    }

    fn wait(&self, ready: impl Fn(&Disk) -> bool) {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let waited = self
            .moved
            .wait_timeout_while(state, PATIENCE, |state| !ready(state));
        let (state, waited) = waited.unwrap_or_else(PoisonError::into_inner);
        drop(state);
        assert!(!waited.timed_out(), "диск так и не дождались");
    }
}

impl ProjectWriter for StuckDisk {
    fn write(&self, path: &Path, bytes: &[u8], over: Over) -> Result<SystemTime, WriteError> {
        self.change(|disk| disk.is_reached = true);
        self.wait(|disk| disk.is_free);
        AtomicProjectWriter::new().write(path, bytes, over)
    }
}

/// Отпускает диск, чем бы проверка ни кончилась: иначе за ним повис бы чужой поток.
struct Frees(Arc<StuckDisk>);

impl Drop for Frees {
    fn drop(&mut self) {
        self.0.change(|disk| disk.is_free = true);
    }
}

struct Bench {
    folder: TempDir,
    film: PathBuf,
    disk: Arc<StuckDisk>,
    /// Вместо помощника, который пишет видео.
    runner: FakeRunner,
    /// Вместо сети.
    models: FakeModels,
    /// Вместо пробы эффектов в отдельном процессе.
    judge: FakeJudge,
    service: Service,
    address: String,
    entrance: Entrance,
    connector: ConnectorId,
}

impl Bench {
    /// Служба с проектом на этом диске и коннектор, которому можно править и сохранять.
    fn new() -> Self {
        Self::with(Fixture::load(FixtureId::MixedMedia).into_project())
    }

    fn with(project: Project) -> Self {
        Self::judging(project, FakeJudge::passing())
    }

    /// Незнакомые эффекты пробует этот судья.
    fn judging(project: Project, judge: FakeJudge) -> Self {
        let hands = (FakeModels::default(), fake::prompt_objects());
        Self::made_by(project, judge, hands)
    }

    /// Предметы вырезает этот, и сети у него на месте.
    fn cutting(project: Project, making: &FakeMaskMaking) -> Self {
        let objects = ObjectMeans::default().masked_by(fake::masks(making));
        let hands = (fake::library_for_masks(), objects);
        Self::made_by(project, FakeJudge::passing(), hands)
    }

    fn made_by(
        project: Project,
        judge: FakeJudge,
        (models, objects): (FakeModels, ObjectMeans),
    ) -> Self {
        let folder = TempDir::new("serve-end");
        let film = folder.file("film.fcreator");
        save_document(&project, &film, &AtomicProjectWriter::new()).unwrap();
        let disk = Arc::<StuckDisk>::default();
        let home = ProjectHome::written_by(disk.clone());
        let settings = SettingsHome::in_memory();
        // Последняя запись — забота самой остановки, а не автосохранения.
        settings.change_as_owner(Cause::kernel(), &settings.now(), |own| own.autosave = false);
        let runner = FakeRunner::default();
        let cache = crate::engine::cache_care::CacheCare::of(folder.file("cache"));
        let hands = Hands {
            runner: Box::new(runner.clone()),
            models: Arc::new(models.clone()),
            examine: examine_by_name(),
            drafts: crate::session::works::DraftBook::at(folder.file("drafts")),
            makers: Makers {
                judging: judging(&judge),
                ..makers()
            },
            cleaner: crate::session::services::media::fake::FakeVoices::default().cleaner(),
            ear: Arc::new(crate::engine::speech::fake::FakeSpeech::default()),
            bin: crate::session::services::media::fake::bin(),
            objects,
            cache,
        };
        let service = {
            let black_box = BlackBox::absent(settings.now().black_box.recorder(None));
            let homes = (settings, ShelvesHome::in_memory());
            Service::open_with(home, hands, Some(film.clone()), homes, black_box)
        };
        let mut service = service.unwrap();
        service
            .home
            .keep_copies_in(SafePlaces::within(folder.path()));
        // Помощник проверок отмену слышит, но о конце сам не говорит.
        service.helper_leaves_within = Duration::from_millis(200);
        let door = DoorSettings {
            local: true,
            folder: Some(folder.file("run")),
            ..DoorSettings::default()
        };
        let addresses = service.open_door(&door, &ClientSettings::default());
        let name = "Helper".to_owned();
        let profile = Profile::LocalProgram;
        let added = lock(&service.desk).carry_out(DoorAction::Add { name, profile });
        let Ok(DoorAnswer::Secret { connector, secret }) = added else {
            panic!("коннектор не заведён: {added:?}");
        };
        let entrance = Entrance::knock(connector.as_str(), secret.reveal()).unwrap();
        let bench = Self {
            address: addresses.unwrap().remove(0),
            folder,
            film,
            disk,
            runner,
            models,
            judge,
            service,
            entrance,
            connector,
        };
        bench.allow([]);
        bench
    }

    /// Правит, сохраняет, выводит видео и трогает файлы своей папки, а сверх того может ещё это.
    fn allow(&self, more: impl IntoIterator<Item = Right>) {
        let access = Access {
            folders: vec![self.folder.path().display().to_string()],
            export: Decision::Allow,
            ..Access::usual(Level::Edit)
        };
        let set = DoorAction::SetGrants {
            connector: self.connector.clone(),
            grants: access.grants_with(more),
        };
        lock(&self.service.desk).carry_out(set).unwrap();
    }

    fn connect(&self) -> Client {
        let settings = Settings {
            answer_within: PATIENCE,
            reconnect_for: Duration::ZERO,
            ..Settings::named("Helper").unwrap()
        };
        let local = Local::at(&self.address);
        Client::connect(local, self.entrance.clone(), settings).unwrap()
    }

    /// Молчащего помощника ждут не дольше этого. Зовут раньше первого заказа: прежний поток экспорта уходит вместе со своим.
    fn hurries_exports(&mut self, patience: Duration) {
        let service = &mut self.service;
        service.silence = patience;
        service.helper_leaves_within = Duration::from_millis(200);
        service.engine.hurry_exports(patience);
        let owner = OwnerReads::TheTerminal;
        service.engine.carry_exports(&service.host, owner).unwrap();
    }

    /// Программа заказала видео и ушла, не дождавшись.
    fn leaves_an_export(&self) {
        let output = self.folder.file("film.mp4");
        let input = json!({ "path": output, "if_client_leaves": "finish" });
        self.connect().export(input).unwrap();
        let until = Instant::now() + PATIENCE;
        while self.runner.script().started.is_empty() {
            assert!(Instant::now() < until, "видео не начали");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Программа сохраняет проект, и запись застревает. Уже после этого выходит ещё одна правка, с квитанцией.
    fn stuck_while_saving(&self) -> JoinHandle<Result<Value, Error>> {
        let saving = self.connect();
        mark(&saving, "1s").unwrap();
        let saving = std::thread::spawn(move || saving.act("project.save", json!({})));
        self.disk.wait(|disk| disk.is_reached);
        mark(&self.connect(), "2s").unwrap();
        saving
    }
}

/// Диск ожил, и повисшая запись дошла до конца: замка после неё нет. Иначе она легла бы в уже убранную папку.
fn wait_for_the_late_write(folder: &TempDir, film: &Path, before: usize) {
    let began = Instant::now();
    let is_locked = || {
        let names = folder.entries();
        names.iter().any(|name| name.ends_with(".lock"))
    };
    while markers_in(film) == before || is_locked() {
        assert!(began.elapsed() < PATIENCE, "запись так и висит");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn untold_in(own: &Path) -> Vec<PathBuf> {
    SafePlaces::within(own).untold(&[])
}

/// Копии, лежащие в стороне. О каждой скажут при следующем запуске окна.
fn kept_in(folder: &TempDir) -> Vec<PathBuf> {
    untold_in(folder.path())
}

fn mark(client: &Client, at: &str) -> Result<Receipt, Error> {
    let revision = client.situation()?.revision;
    mark_in(client, VariantId::MAIN, revision, at)
}

fn mark_in(
    client: &Client,
    variant: VariantId,
    revision: Revision,
    at: &str,
) -> Result<Receipt, Error> {
    let edit = client.edit(Place::root(variant), revision);
    edit.command("marker.add", json!({ "at": at })).send()
}

/// Сколько маркеров в каждой рабочей ветке файла.
fn markers_beside(path: &Path) -> Vec<(String, usize)> {
    let variants = load_document(path).unwrap().variants.list.into_iter();
    let told = variants.map(|own| (own.name, own.document.markers().len()));
    told.collect()
}

fn markers_in(path: &Path) -> usize {
    load_document(path).unwrap().document.markers().len()
}

/// Просьба закончить, пришедшая столько раз.
fn asked(times: usize) -> Stop {
    let stop = Stop::on(stream::pending()).unwrap();
    for _ in 0..times {
        stop.another().send(Ending::Asked).unwrap();
    }
    stop
}

/// Проект без единого файла: выводить его можно на любом компьютере.
fn titled() -> Project {
    let mut project = Project::new(Default::default());
    let track = project.add_track(TrackKind::Text, "T1");
    let range = TimeRange::new(Time::ZERO, Time::try_from_secs_f64(1.0).unwrap()).unwrap();
    let title = ClipSpec::text("Гость", "Гость", range);
    project.add_clip(track, title).unwrap();
    project
}

/// Запустивший ушёл, а видео просил дописать и без него: служба уходит последней.
#[test]
fn a_service_left_alone_finishes_the_video() {
    let bench = Bench::with(titled());
    bench.disk.change(|disk| disk.is_free = true);
    bench.leaves_an_export();
    let runner = bench.runner.clone();
    let is_written = Arc::<AtomicBool>::default();
    let writing = std::thread::spawn({
        let is_written = Arc::clone(&is_written);
        move || {
            // Служба к этому времени уже заканчивает. Уйди она раньше, флаг застали бы неподнятым.
            std::thread::sleep(Duration::from_millis(300));
            is_written.store(true, Ordering::SeqCst);
            runner.send(RunEvent::Finished);
        }
    });
    let stop = Stop::on(stream::pending()).unwrap();
    stop.another().send(Ending::LeftAlone).unwrap();
    bench.service.serve_until(&stop).unwrap();
    assert!(is_written.load(Ordering::SeqCst), "видео бросили");
    assert_eq!(bench.runner.script().cancelled, 0);
    writing.join().unwrap();
}

/// Физику закрепили за проектом. Экспорт без окна берёт её там же, где окно: рядом с файлом. Полки служба собирает раньше, чем узнаёт, какой проект
/// открыт.
#[test]
fn an_export_takes_the_physics_kept_with_the_project() {
    let bench = Bench::with(titled());
    bench.disk.change(|disk| disk.is_free = true);
    bench.leaves_an_export();
    let beside = crate::engine::solids::folder_beside(&bench.film);
    let script = bench.runner.script();
    assert_eq!(script.started[0].kept_physics(), Some(&*beside));
}

/// Помощник завис: ни хода, ни конца. Служба ждёт его столько, сколько велено, а потом отменяет и уходит. Пока он подаёт
/// голос, срок идёт заново.
#[test]
fn a_silent_export_does_not_hold_the_service_forever() {
    let mut bench = Bench::with(titled());
    bench.disk.change(|disk| disk.is_free = true);
    bench.hurries_exports(Duration::from_millis(600));
    bench.leaves_an_export();
    let runner = bench.runner.clone();
    let talking = std::thread::spawn(move || {
        for step in 1..=4 {
            std::thread::sleep(Duration::from_millis(300));
            assert_eq!(runner.script().cancelled, 0, "живой экспорт отменили");
            runner.send(RunEvent::Progress(step as f32 / 10.0));
        }
    });
    let stop = Stop::on(stream::pending()).unwrap();
    stop.another().send(Ending::LeftAlone).unwrap();
    let began = Instant::now();
    bench.service.serve_until(&stop).unwrap();
    talking.join().unwrap();
    assert_eq!(bench.runner.script().cancelled, 1);
    assert!(began.elapsed() < PATIENCE);
}

/// После отмены служба ещё двигает очередь: иначе зависшего помощника некому добить, и он пережил бы её.
#[test]
fn the_service_leaves_after_its_helper() {
    let mut bench = Bench::with(titled());
    bench.disk.change(|disk| disk.is_free = true);
    bench.leaves_an_export();
    bench.service.helper_leaves_within = PATIENCE;
    let runner = bench.runner.clone();
    let is_gone = Arc::<AtomicBool>::default();
    let leaving = std::thread::spawn({
        let is_gone = Arc::clone(&is_gone);
        move || {
            while runner.script().cancelled == 0 {
                std::thread::sleep(Duration::from_millis(1));
            }
            std::thread::sleep(Duration::from_millis(100));
            is_gone.store(true, Ordering::SeqCst);
            runner.send(RunEvent::Cancelled);
        }
    });
    bench.service.serve_until(&asked(1)).unwrap();
    assert!(is_gone.load(Ordering::SeqCst), "служба ушла раньше");
    leaving.join().unwrap();
}

/// Закончить просит система: видео не ждут, а отменяют, и помощник уберёт недописанное.
#[test]
fn a_signal_does_not_wait_for_the_video() {
    let bench = Bench::with(titled());
    bench.disk.change(|disk| disk.is_free = true);
    bench.leaves_an_export();
    bench.service.serve_until(&asked(1)).unwrap();
    assert_eq!(bench.runner.script().cancelled, 1);
}

/// Чужая запись застряла насовсем. Вся работа, вместе с правкой после неё, лежит в стороне, и сказано где.
#[test]
fn a_stuck_write_does_not_take_the_confirmed_work_with_it() {
    let bench = Bench::new();
    let before = markers_in(&bench.film);
    let frees = Frees(Arc::clone(&bench.disk));
    let saving = bench.stuck_while_saving();
    // Второй раз просят того, кто слишком долго заканчивает: ждать он перестаёт.
    let lost = bench.service.serve_until(&asked(2)).unwrap_err();
    let kept = kept_in(&bench.folder);
    let [kept] = &kept[..] else {
        panic!("копия одна: {kept:?}");
    };
    assert_eq!(markers_in(kept), before + 2, "в стороне лежит всё");
    assert_eq!(markers_in(&bench.film), before, "файл прежний, но целый");
    let said = lost.to_string();
    assert!(said.contains(&kept.display().to_string()), "{said}");
    drop(frees);
    assert!(saving.join().unwrap().is_err(), "ответить уже некому");
    wait_for_the_late_write(&bench.folder, &bench.film, before);
}

/// Записать проект не вышло, а в нём есть рабочая ветка с непринятой работой. В стороне лежит и она: больше ей быть негде.
#[test]
fn a_failed_write_does_not_lose_the_variants() {
    let bench = Bench::new();
    let before = markers_in(&bench.film);
    let client = bench.connect();
    let wanted = MakeVariant {
        name: "Helper".to_owned(),
        parent: VariantId::MAIN,
        at: None,
    };
    let made = client.make_variant(&wanted).unwrap();
    mark_in(&client, made.id, made.revision, "3s").unwrap();
    let frees = Frees(Arc::clone(&bench.disk));
    let saving = bench.stuck_while_saving();
    bench.service.serve_until(&asked(2)).unwrap_err();
    let kept = kept_in(&bench.folder);
    assert_eq!(markers_in(&kept[0]), before + 2);
    let own = ("Helper".to_owned(), before + 1);
    assert_eq!(markers_beside(&kept[0]), [own]);
    drop(frees);
    drop(saving.join().unwrap());
}

/// Копию приняла только папка в памяти компьютера. Служба уходит с ошибкой и говорит, где работа и сколько она там проживёт.
#[test]
fn a_copy_in_memory_is_told_for_what_it_is() {
    let (bench, memory) = (Bench::new(), TempDir::new("serve-memory"));
    bench.disk.change(|disk| disk.is_free = true);
    let before = markers_in(&bench.film);
    let places = SafePlaces::of(None, [memory.path().to_owned()]);
    let places = places.that_live(Lifetime::UntilRestart);
    bench.service.home.keep_copies_in(places.clone());
    mark(&bench.connect(), "1s").unwrap();
    let rights = |mode| {
        let rights = std::os::unix::fs::PermissionsExt::from_mode(mode);
        std::fs::set_permissions(bench.folder.path(), rights).unwrap();
    };
    // Ни в свой файл, ни рядом с ним.
    rights(0o500);
    let ended = bench.service.serve_until(&asked(1));
    rights(0o700);
    let said = ended.unwrap_err().to_string();
    assert!(said.contains("only until the computer restarts"), "{said}");
    assert_eq!(markers_in(&places.untold(&[])[0]), before + 1);
}

/// Диск перестал отвечать в самый последний миг. Ждут его недолго, а вся работа ложится в стороне: сеть и съёмный диск не должны
/// забирать её с собой.
#[test]
fn a_disk_that_hangs_at_the_end_does_not_take_the_work() {
    let mut bench = Bench::new();
    let before = markers_in(&bench.film);
    mark(&bench.connect(), "1s").unwrap();
    let frees = Frees(Arc::clone(&bench.disk));
    bench.service.disk_answers_within = Duration::from_millis(100);
    bench.service.patience = Duration::from_millis(100);
    let began = Instant::now();
    let ended = bench.service.serve_until(&asked(1));
    let said = ended.unwrap_err().to_string();
    assert!(said.contains("the disk does not answer"), "{said}");
    assert!(began.elapsed() < Duration::from_secs(5), "ждали диска");
    let kept = kept_in(&bench.folder);
    assert_eq!(markers_in(&kept[0]), before + 1);
    drop(frees);
    wait_for_the_late_write(&bench.folder, &bench.film, before);
}

/// Диск медленный, но живой. Сначала работа на всякий случай ложится в сторону; потом служба дожидается чужой записи, дописывает
/// в тот же файл то, что вышло после неё, и копию, которая больше не нужна, убирает.
#[test]
fn a_slow_write_is_waited_for_and_the_rest_is_saved_after_it() {
    let mut bench = Bench::new();
    bench.service.disk_answers_within = Duration::from_millis(500);
    let before = markers_in(&bench.film);
    let frees = Frees(Arc::clone(&bench.disk));
    let saving = bench.stuck_while_saving();
    // Диск оживает, когда копия уже лежит: служба к этому времени ждёт.
    let own = bench.folder.path().to_owned();
    let freeing = std::thread::spawn(move || {
        while untold_in(&own).is_empty() {
            std::thread::sleep(Duration::from_millis(1));
        }
        drop(frees);
    });
    bench.service.serve_until(&asked(1)).unwrap();
    assert_eq!(markers_in(&bench.film), before + 2);
    assert!(kept_in(&bench.folder).is_empty(), "копия больше не нужна");
    freeing.join().unwrap();
    drop(saving.join().unwrap());
}

/// Сигналы системы больше не слышны. Служба не остаётся глухой навсегда: сохраняет проект и уходит, назвав причину.
#[test]
fn a_service_that_cannot_hear_signals_saves_and_leaves() {
    let broken = || Err(io::Error::other("the pipe is broken"));
    type Signals = stream::Iter<std::vec::IntoIter<io::Result<async_signal::Signal>>>;
    let cases: [(Signals, &str); 2] = [
        (stream::iter(vec![broken()]), "the pipe is broken"),
        (stream::iter(Vec::new()), "stopped sending"),
    ];
    for (signals, why) in cases {
        let bench = Bench::new();
        let before = markers_in(&bench.film);
        bench.disk.change(|disk| disk.is_free = true);
        mark(&bench.connect(), "1s").unwrap();
        let stop = Stop::on(signals).unwrap();
        let ended = bench.service.serve_until(&stop).unwrap_err();
        assert!(ended.to_string().contains(why), "{ended}");
        assert_eq!(markers_in(&bench.film), before + 1);
    }
}

/// Локальный канал есть не на всякой системе. Где его нет, служба обходится веб-каналом, а без обоих сразу говорит почему.
#[test]
fn the_service_opens_the_channels_this_system_has() {
    let of = |web| DoorSettings {
        web,
        ..DoorSettings::default()
    };
    let open = |web, local| {
        let door = channels(&of(web), local);
        (door.local, door.web)
    };
    assert_eq!(open(false, LocalChannel::Here), (true, false));
    assert_eq!(open(true, LocalChannel::Here), (true, true));
    let elsewhere = LocalChannel::NotOnThisSystem;
    assert_eq!(open(true, elsewhere), (false, true));
    assert_eq!(open(false, elsewhere), (false, false));
    let is_told = NO_CHANNELS.contains("web = true") && NO_CHANNELS.contains("--stdin");
    assert!(is_told, "{NO_CHANNELS}");
}

/// Служба положила копию и ждёт медленный диск. Копию тем временем открыли в другом окне, поправили и сохранили. Диск ожил, и вся
/// работа службы легла в свой файл, но чужой копии она уже не хозяйка.
#[test]
fn a_copy_somebody_works_with_is_not_removed() {
    let mut bench = Bench::new();
    bench.service.disk_answers_within = Duration::from_millis(500);
    let before = markers_in(&bench.film);
    let frees = Frees(Arc::clone(&bench.disk));
    let saving = bench.stuck_while_saving();
    let folder = bench.folder.path().to_owned();
    let freeing = std::thread::spawn(move || {
        while untold_in(&folder).is_empty() {
            std::thread::sleep(Duration::from_millis(1));
        }
        let copy = untold_in(&folder).remove(0);
        let theirs = Project::new(Default::default());
        save_document(&theirs, &copy, &AtomicProjectWriter::new()).unwrap();
        drop(frees);
        copy
    });
    bench.service.serve_until(&asked(1)).unwrap();
    let copy = freeing.join().unwrap();
    assert_eq!(markers_in(&bench.film), before + 2);
    let kept = load_document(&copy).unwrap().document;
    assert_eq!(kept.clip_count(), 0, "правка человека цела");
    drop(saving.join().unwrap());
}

/// Личная папка была закрыта, и копия легла рядом с проектом. Службу перезапустили с другим проектом — о первом она знает из недавних, и копию находит.
#[test]
fn a_restarted_service_looks_beside_the_projects_known_here() {
    let folder = TempDir::new("serve-recent");
    let (film, settings) = (
        folder.file("one/film.fcreator"),
        folder.file("workspace.toml"),
    );
    std::fs::create_dir(film.parent().unwrap()).unwrap();
    let text = format!("version = 2\n[recent]\nfiles = [{film:?}]\n");
    std::fs::write(&settings, text).unwrap();
    let home = ProjectHome::default();
    let bench = Bench::new();
    let work = crate::session::project::Work::of(&bench.service.host, &home);
    let beside = SafePlaces::within(film.parent().unwrap())
        .keep_calmly(work)
        .unwrap();
    let copy = film.with_file_name("film (unsaved copy).fcreator");
    let note = |path: &Path| {
        let name = path.file_name().unwrap().to_str().unwrap();
        path.with_file_name(format!(".{name}.note"))
    };
    std::fs::rename(note(beside.path()), note(&copy)).unwrap();
    std::fs::rename(beside.path(), &copy).unwrap();
    drop(beside);
    let known = SettingsHome::at(settings.clone());
    let usual = SafePlaces::within(&folder.file("own"));
    assert!(usual.untold(&[]).is_empty());
    assert_eq!(near_known_projects(usual, &known).untold(&[]), [copy]);
}

/// Список из командной строки называет роль: иначе коннектор с ролью выглядел бы как коннектор без прав.
#[test]
fn the_list_of_connectors_names_the_worn_role() {
    let bench = Bench::new();
    let name = "Colorist".to_owned();
    let from = bench.connector.clone();
    lock(&bench.service.desk)
        .carry_out(DoorAction::MakeRole { name, from })
        .unwrap();
    let view = lock(&bench.service.desk).view();
    let line = super::connectors::line_of(&view.connectors[0]);
    assert!(line.contains("role Colorist"), "{line}");
    assert!(!line.contains("none"), "{line}");
}
