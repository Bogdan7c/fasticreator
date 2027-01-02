//! Которая работа новее и что решает ответ человека. Судят об этом по месту в самой работе, а часы, содержимое и то, какая папка ответила первой, не решают ничего.
use super::{offered::Survivor, *};
use crate::{
    ending::{AtTheEnd, Kept, LastSave},
    saving::KeepsDiscarded,
    session::project::slow_file::SlowFile,
};
use std::{fs, os::unix::fs::PermissionsExt as _, time::Instant};

const COPIES: &str = "Unsaved projects";
const MONTH: Duration = Duration::from_secs(30 * 24 * 60 * 60);
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

impl Desk {
    /// Вышел срок страховочной копии.
    pub(super) fn copy_is_due(&self) -> Result<PathBuf, NotSafe> {
        let work = Arc::new(Work::of(&self.host, &self.home));
        let kept = self.home.keep_safe(&work, &|| PATIENCE);
        kept.map(|copy| copy.path().to_owned())
    }

    /// Открывает то, что предложили, как сделал бы человек в новом окне.
    fn opens_the_offered(&self) -> PathBuf {
        let found = self.home.left_over().0.copies.remove(0).copy;
        let path = found.path.clone();
        let next = Next::File(Box::new(self.home.read(found).unwrap()));
        let parting = self.host.parting_with_all();
        self.home.replace(&self.host, next, parting).unwrap();
        path
    }

    fn removes_a_marker(&self) {
        let view = self.session.view(self.owner).unwrap();
        let marker = view.confirmed.markers().iter().next().unwrap().id();
        let command = EditorCommand::DeleteMarker { marker };
        self.session
            .apply(self.owner, Place::MAIN, command)
            .unwrap();
    }

    fn offers(&self) -> Vec<PathBuf> {
        let copies = self.home.left_over().0.copies.into_iter();
        copies.map(|found| found.copy.path).collect()
    }
}

/// Соседнее окно: проект у него свой, а личная папка общая.
fn another_window(places: &SafePlaces) -> Desk {
    let desk = Desk::of_service();
    desk.home.keep_copies_in(places.clone());
    desk
}

/// Программу убили: замков не стало, а всё, что лежало, лежит.
fn is_killed(desk: Desk) {
    desk.home.let_go();
    drop(desk);
}

/// Спасённую работу открыли, метку убрали и начали «Сохранить как», а диск медленный. Метку вернули, и страховочная копия легла. Потом файл дописали: в нём
/// работа без метки. Возвращённая метка есть только в копии, и запись, начатая раньше, её не убирает.
#[test]
fn a_slow_save_removes_only_what_it_holds() {
    let desk = Desk::of_service();
    desk.home
        .keep_copies_in(SafePlaces::within(desk.folder.path()));
    desk.open_the_rescued_copy_as_it_is();
    let marks = desk.markers();
    desk.removes_a_marker();
    let (to, about) = (
        Destination::free(&desk.file("film.fcreator")),
        desk.host.project_turn(),
    );
    let slow = desk
        .home
        .begin_save(&desk.host, to, about, None, Cause::kernel());
    desk.session.undo(desk.owner).unwrap();
    assert_eq!(desk.markers(), marks);
    desk.copy_is_due().unwrap();
    slow.ok()
        .unwrap()
        .carry_out(&desk.host, &AtomicProjectWriter::new())
        .unwrap();
    desk.home.let_go();
    let offered = desk.offers();
    assert_eq!(offered.len(), 1, "{offered:?}");
    assert_eq!(markers_in(&offered[0]), marks);
}

/// Вторая копия легла, а первую убрать не успели: программу убили. Вторую открыли и от неё отказались. Первая старше её, и отказ — о ней тоже.
#[test]
fn a_refusal_covers_the_older_copies_of_the_same_work() {
    let desk = Desk::of_service();
    let places = SafePlaces::within(desk.folder.path());
    desk.home.keep_copies_in(places.clone());
    desk.mark(1.0);
    let first = Survivor::of(&desk.copy_is_due().unwrap());
    desk.mark(2.0);
    let second = desk.copy_is_due().unwrap();
    first.is_still_there();
    is_killed_but_kept(&desk);

    let next = another_window(&places);
    assert_eq!(next.offers(), std::slice::from_ref(&second));
    assert_eq!(next.opens_the_offered(), second);
    next.home.is_closed(None, Left::Declined);
    is_killed(next);
    let again = another_window(&places).offers();
    assert!(again.is_empty(), "предложили старое: {again:?}");
}

/// То же, что [`is_killed`], а папка остаётся: в ней лежат копии.
fn is_killed_but_kept(desk: &Desk) {
    desk.home.let_go();
}

/// Одну копию открыли дважды, и работа пошла в две стороны. Отказ от одной другую не уносит.
#[test]
fn a_refusal_of_one_branch_leaves_the_other() {
    let desk = Desk::of_service();
    let places = SafePlaces::within(desk.folder.path());
    desk.home.keep_copies_in(places.clone());
    desk.mark(1.0);
    let common = desk.copy_is_due().unwrap();
    is_killed_but_kept(&desk);
    let branch = |second: f64| {
        let window = another_window(&places);
        let next = Next::File(Box::new(window.home.read(common.clone()).unwrap()));
        let parting = window.host.parting_with_all();
        window.home.replace(&window.host, next, parting).unwrap();
        window.mark(second);
        let copy = window.copy_is_due().unwrap();
        (window, copy)
    };
    let (first, kept) = branch(2.0);
    is_killed(first);
    let (second, _) = branch(3.0);
    second.home.is_closed(None, Left::Declined);
    is_killed(second);
    assert_eq!(another_window(&places).offers(), [kept]);
}

/// Часы перевели назад, и новая копия по ним старше прежней. Предлагают всё равно её.
#[test]
fn the_clock_does_not_tell_which_copy_is_newer() {
    let desk = Desk::of_service();
    let places = SafePlaces::within(desk.folder.path());
    desk.home.keep_copies_in(places.clone());
    desk.mark(1.0);
    let first = Survivor::of(&desk.copy_is_due().unwrap());
    desk.mark(2.0);
    let second = desk.copy_is_due().unwrap();
    first.is_still_there();
    let long_ago = SystemTime::now() - MONTH;
    let file = fs::File::options().write(true).open(&second).unwrap();
    file.set_modified(long_ago).unwrap();
    is_killed_but_kept(&desk);
    assert_eq!(another_window(&places).offers(), [second]);
}

/// Прежняя копия нашлась сразу, а диск со свежей ещё просыпается. Программа просит самую свежую — и её дожидаются, а не отдают старую.
#[test]
fn the_newest_copy_is_waited_for() {
    let desk = Desk::of_service();
    let [own, shared] = ["own", "shared"].map(|name| {
        let folder = desk.file(name);
        fs::create_dir(&folder).unwrap();
        folder
    });
    let places = |own| SafePlaces::of(own, [shared.clone()]).that_live(Lifetime::Lasting);
    desk.home.keep_copies_in(places(None));
    desk.mark(1.0);
    let first = Survivor::of(&desk.copy_is_due().unwrap());
    desk.home.keep_copies_in(places(Some(own)));
    desk.mark(2.0);
    let second = desk.copy_is_due().unwrap();
    let marks = desk.markers();
    first.is_still_there();
    is_killed_but_kept(&desk);

    let next = another_window(&desk.home.safe_places());
    let inside = fs::read(&second).unwrap();
    fs::remove_file(&second).unwrap();
    let slow = SlowFile::at(second, inside);
    let opened = std::thread::scope(|scope| {
        scope.spawn(|| slow.while_it_is_read(|| std::thread::sleep(Duration::from_millis(800))));
        next.act_as(next.owner, OPEN, json!({ "copy": "newest" }))
    });
    opened.unwrap();
    assert_eq!(next.markers(), marks);
}

/// Копия, от которой отказались: её срок считают с этого мига.
fn discarded(places: &SafePlaces) -> PathBuf {
    let desk = another_window(places);
    desk.mark(1.0);
    let copy = desk.copy_is_due().unwrap();
    desk.home.is_closed(None, Left::Declined);
    is_killed(desk);
    copy
}

/// Следующий запуск через `later`: ищет оставшееся и прибирает за прежними.
fn launches_in(places: &SafePlaces, later: Duration) {
    let places = places.clone().keeping_discarded(KeepsDiscarded {
        for_at_least: MONTH,
        then_waits: DAY,
    });
    let places = places.at(move || SystemTime::now() + later);
    places.untold_now(&[]);
}

/// Часы перевели на месяц вперёд и вернули. Копия, от которой отказались только что, цела: сразу её не убирают. А прошёл срок и правда — убирают.
#[test]
fn a_clock_moved_forward_removes_nothing_at_once() {
    let folder = TempDir::new("clock");
    let places = SafePlaces::within(folder.path());
    let copy = discarded(&places);
    launches_in(&places, MONTH + DAY);
    assert!(copy.exists(), "часы перевели, а копии уже нет");
    launches_in(&places, Duration::ZERO);
    launches_in(&places, MONTH + DAY);
    assert!(copy.exists(), "вернувшиеся часы ничего не исправили");
    launches_in(&places, MONTH + DAY + DAY + DAY);
    assert!(!copy.exists(), "срок вышел, а копия лежит");
}

/// Одно окно решило, что срок копии вышел, а другое в этот миг записало на её место настоящий проект и закрылось. Файл, который человек сохранил сам, уборке не
/// принадлежит.
#[test]
fn a_project_saved_over_an_expired_copy_stays() {
    let folder = TempDir::new("saved-over");
    let places = SafePlaces::within(folder.path());
    let copy = discarded(&places);
    let long_gone = MONTH + DAY;
    launches_in(&places, long_gone);
    let saves_over = {
        let (places, copy) = (places.clone(), copy.clone());
        let once = AtomicBool::new(false);
        move |step: Step, _: &Path| {
            if step == Step::Sweep && !once.swap(true, Ordering::AcqRel) {
                let other = another_window(&places);
                (1..=7).for_each(|second| other.mark(f64::from(second)));
                let seen = FilePrint::on_disk(&copy).unwrap().unwrap();
                write(
                    &other.host,
                    &other.home,
                    Destination::replacing(&copy, seen),
                    other.host.project_turn(),
                    Cause::kernel(),
                )
                .unwrap();
                is_killed(other);
            }
            Ok(())
        }
    };
    let sweeping = places.on_disk(|| PATIENCE, saves_over);
    launches_in(&sweeping, long_gone + DAY + DAY);
    assert!(copy.exists(), "настоящий проект удалили");
    assert!(markers_in(&copy) >= 7);
}

/// Проект лежит в памяти, а первая копия — на диске. Диск кончился, и следующая копия легла рядом с проектом. Перезагрузки она не переживёт, поэтому прежнюю не заменяет, и
/// сбережённой такая работа не считается.
#[test]
fn a_copy_beside_a_project_in_memory_is_not_safe() {
    let desk = Desk::of_service();
    let [own, memory] = ["own", "memory"].map(|name| {
        let folder = desk.file(name);
        fs::create_dir(&folder).unwrap();
        folder
    });
    desk.act(SAVE_AS, json!({ "path": memory.join("film.fcreator") }))
        .unwrap();
    let lives = |place: &Path| match place.components().any(|part| part.as_os_str() == "memory") {
        true => Lifetime::UntilRestart,
        false => Lifetime::Lasting,
    };
    let is_full = Arc::<AtomicBool>::default();
    let places = SafePlaces::within(&own).that_answer(lives);
    let places = places.on_disk(|| PATIENCE, {
        let (is_full, own) = (is_full.clone(), own.clone());
        move |step, path| match step {
            Step::Copy if path.starts_with(&own) && is_full.load(Ordering::Acquire) => {
                Err(std::io::ErrorKind::StorageFull.into())
            }
            _ => Ok(()),
        }
    });
    desk.home.keep_copies_in(places);
    desk.mark(1.0);
    let on_disk = desk.copy_is_due().unwrap();
    is_full.store(true, Ordering::Release);
    desk.mark(2.0);
    let kept = desk.copy_is_due();
    assert!(
        matches!(kept, Err(NotSafe::UntilRestart { .. })),
        "{kept:?}"
    );
    assert!(on_disk.exists(), "перезагрузка сотрёт всё");
}

/// Спасённую работу записали в файл, а лежит он в памяти компьютера. Копия на диске остаётся: перезагрузка файл сотрёт, и тогда о ней спросят. Запишут на диск — уйдёт и она.
#[test]
fn a_project_saved_in_memory_does_not_replace_its_copy() {
    let desk = Desk::of_service();
    let in_memory = desk.file("in-memory");
    fs::create_dir(&in_memory).unwrap();
    let copy = desk.open_the_rescued_copy_as_it_is();
    let places = desk.home.safe_places();
    let places = places.that_answer(|folder| match folder.ends_with("in-memory") {
        true => Lifetime::UntilRestart,
        false => Lifetime::Lasting,
    });
    desk.home.keep_copies_in(places.clone());
    desk.mark(2.0);
    let film = in_memory.join("film.fcreator");
    desk.act(SAVE_AS, json!({ "path": film })).unwrap();
    desk.home.let_go();
    assert!(
        places.untold(std::slice::from_ref(&film)).is_empty(),
        "пока файл цел, спрашивать не о чем"
    );
    assert!(copy.exists());
    fs::remove_file(&film).unwrap();
    assert_eq!(
        places.untold(&[film]),
        std::slice::from_ref(&copy),
        "перезагрузили"
    );
    desk.act(SAVE_AS, json!({ "path": desk.file("film.fcreator") }))
        .unwrap();
    assert!(!copy.exists());
}

/// Личная папка закрыта, и копия легла рядом с проектом. Недавние проекты человек помнить запретил. Следующий запуск о ней всё равно знает.
#[test]
fn a_copy_beside_a_project_is_found_without_the_recent_projects() {
    let desk = Desk::of_service();
    let [own, shared, films] = ["own", "shared", "films"].map(|name| {
        let folder = desk.file(name);
        fs::create_dir(&folder).unwrap();
        folder
    });
    desk.act(SAVE_AS, json!({ "path": films.join("film.fcreator") }))
        .unwrap();
    let allow = |mode| fs::set_permissions(&own, fs::Permissions::from_mode(mode)).unwrap();
    allow(0o500);
    let places = SafePlaces::of(Some(own.clone()), [shared]).that_live(Lifetime::Lasting);
    desk.home.keep_copies_in(places.clone());
    desk.mark(1.0);
    let copy = desk.copy_is_due().unwrap();
    assert!(copy.starts_with(&films));
    is_killed_but_kept(&desk);
    let found = another_window(&places).offers();
    allow(0o700);
    assert_eq!(found, [copy]);
}

/// От работы отказались, а папка её копии закрыта: записать это рядом с ней нельзя. Папку открыли, срок вышел — копию убирают, как любую другую.
#[test]
fn a_refused_copy_in_a_closed_folder_goes_in_its_time() {
    let desk = Desk::of_service();
    let [own, shared] = ["own", "shared"].map(|name| {
        let folder = desk.file(name);
        fs::create_dir(&folder).unwrap();
        folder
    });
    let places = SafePlaces::of(Some(own), [shared]).that_live(Lifetime::Lasting);
    desk.home.keep_copies_in(places.clone());
    desk.mark(1.0);
    let copy = desk.copy_is_due().unwrap();
    let folder = copy.parent().unwrap();
    let allow = |mode| fs::set_permissions(folder, fs::Permissions::from_mode(mode)).unwrap();
    allow(0o500);
    desk.home.is_closed(None, Left::Declined);
    desk.home.let_go();
    allow(0o700);
    launches_in(&places, MONTH + DAY);
    launches_in(&places, MONTH + DAY + DAY + DAY);
    assert!(!copy.exists(), "срок вышел, а копия лежит");
}

/// Автосохранение пишет файл, и в этот миг программа просит сохранить. «Занято» ей не говорят: её запись начинается, когда кончится та.
#[test]
fn a_save_waits_for_the_autosave() {
    let desk = Desk::of_service();
    let film = desk.file("film.fcreator");
    desk.act(SAVE_AS, json!({ "path": film })).unwrap();
    desk.mark(1.0);
    let itself = desk
        .home
        .begin_autosave(&desk.host, AutosaveScope::Everything)
        .unwrap();
    desk.mark(2.0);
    let marks = desk.markers();
    let saved = std::thread::scope(|scope| {
        let asking = scope.spawn(|| desk.act(SAVE, Value::Null));
        let began = Instant::now();
        while began.elapsed() < Duration::from_millis(200) && !asking.is_finished() {
            std::thread::sleep(Duration::from_millis(1));
        }
        itself
            .carry_out(&desk.host, &AtomicProjectWriter::new())
            .unwrap();
        asking.join().unwrap()
    });
    saved.unwrap();
    assert_eq!(markers_in(&film), marks);
}

/// Последняя запись службы, как её просит система.
#[test]
fn the_kept_work_is_the_last_one_even_after_a_late_save() {
    let desk = Desk::of_service();
    desk.home
        .keep_copies_in(SafePlaces::within(desk.folder.path()));
    desk.open_the_rescued_copy_as_it_is();
    desk.removes_a_marker();
    desk.session.undo(desk.owner).unwrap();
    let marks = desk.markers();
    let mut last = LastSave::new(
        desk.host.clone(),
        desk.home.clone(),
        AtTheEnd::AskAutosaving,
    );
    let Ok(Kept::Aside { copy, .. }) = last.keep(PATIENCE, &|| false) else {
        panic!("файла у проекта нет");
    };
    assert_eq!(markers_in(&copy), marks);
    assert_eq!(
        projects_in_copies(&desk),
        2,
        "правленную работу кладут новой"
    );
}

fn projects_in_copies(desk: &Desk) -> usize {
    let names = fs::read_dir(desk.folder.file(COPIES)).unwrap();
    let names = names.map(|entry| entry.unwrap().file_name().into_string().unwrap());
    names.filter(|name| !name.starts_with('.')).count()
}
