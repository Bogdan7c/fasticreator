//! Сберечь мало: следующий запуск обязан ещё и предложить. Копия без записки, зависшая соседняя папка, опоздавший диск — ничто из этого не прячет
//! работу и не выдаёт за неё старую.
use super::*;
use crate::{
    ending::{AtTheEnd, Kept, LastSave},
    session::project::slow_file::SlowFile,
};
use std::{fs, time::Instant};

const COPIES: &str = "Unsaved projects";

fn last_save(desk: &Desk) -> LastSave {
    let own_file = AtTheEnd::AskAutosaving;
    LastSave::new(desk.host.clone(), desk.home.clone(), own_file)
}

/// Служба со своей папкой для копий, где уже лежит одна.
fn with_a_copy() -> (Desk, LastSave, PathBuf) {
    let desk = Desk::of_service();
    desk.home
        .keep_copies_in(SafePlaces::within(desk.folder.path()));
    let mut last = last_save(&desk);
    desk.mark(1.0);
    let Ok(Kept::Aside { copy, .. }) = last.keep(PATIENCE, &|| false) else {
        panic!("копия не легла");
    };
    (desk, last, copy)
}

fn offered(home: &ProjectHome) -> Vec<PathBuf> {
    let copies = home.left_over().0.copies.into_iter();
    copies.map(|found| found.copy.path).collect()
}

fn until(what: &str, is_so: impl Fn() -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !is_so() {
        assert!(Instant::now() < deadline, "так и нет: {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Обычный проект среди копий: человек положил его туда сам. О нём не спрашивают и его не убирают, сколько бы ни лежал.
#[test]
fn an_ordinary_project_among_the_copies_is_left_alone() {
    let (desk, _, copy) = with_a_copy();
    let own = copy.with_file_name("own.fcreator");
    fs::copy(&copy, &own).unwrap();
    desk.home.let_go();
    assert_eq!(offered(&desk.home), std::slice::from_ref(&copy));
    desk.act(SAVE_AS, json!({ "path": desk.file("film.fcreator") }))
        .unwrap();
    desk.home.let_go();
    assert!(offered(&desk.home).is_empty());
    assert!(own.exists() && !copy.exists());
}

/// Личная папка, в которой одну копию не дочитать, и целая копия во временной.
fn beside_a_hung_folder(desk: &Desk) -> (SlowFile, PathBuf) {
    let [own, shared] = ["own", "shared"].map(|name| desk.file(name));
    fs::create_dir_all(own.join(COPIES)).unwrap();
    fs::create_dir(&shared).unwrap();
    let hung = own.join(COPIES).join("film.fcreator");
    let places = |own| SafePlaces::of(own, [shared.clone()]).that_live(Lifetime::Lasting);
    let work = Work::of(&desk.host, &desk.home);
    let copy = places(None).keep_calmly(work).unwrap();
    desk.home.keep_copies_in(places(Some(own)));
    (SlowFile::at(hung, b"{}".to_vec()), copy.path().to_owned())
}

/// Одна папка зависла. Копии из остальных находят и окно, и программа, и служба после перезапуска.
#[test]
fn one_hung_folder_hides_no_copies_of_the_others() {
    let desk = Desk::of_service();
    desk.mark(1.0);
    let marks = desk.markers();
    let (slow, copy) = beside_a_hung_folder(&desk);
    let began = Instant::now();
    let found = offered(&desk.home);
    assert!(began.elapsed() < Duration::from_secs(5), "ждали мёртвую");
    assert_eq!(found, [copy]);
    desk.act(NEW, json!({ "unsaved": "discard", "work": desk.work() }))
        .unwrap();
    desk.act(OPEN, json!({ "copy": "newest" })).unwrap();
    assert_eq!(desk.markers(), marks);
    drop(slow.hold());
}

/// Открыли проект, ничего не поменяли и сохранили, и так раз за разом. Файл остаётся байт в байт прежним: за ним следят и облако, и git. А правка — уже новая работа.
#[test]
fn an_untouched_project_is_the_same_byte_for_byte() {
    let desk = Desk::of_service();
    let film = desk.file("film.fcreator");
    desk.mark(1.0);
    desk.act(SAVE_AS, json!({ "path": film })).unwrap();
    let written = fs::read(&film).unwrap();
    for _ in 0..2 {
        desk.act(OPEN, json!({ "path": film })).unwrap();
        desk.act(SAVE, Value::Null).unwrap();
        assert!(fs::read(&film).unwrap() == written, "файл стал другим");
    }
    desk.mark(2.0);
    desk.act(SAVE, Value::Null).unwrap();
    let marks = |bytes: &[u8]| {
        let file: Value = serde_json::from_slice(bytes).unwrap();
        file["marks"].as_array().unwrap().len()
    };
    let now = fs::read(&film).unwrap();
    assert_eq!(marks(&now), marks(&written) + 1);
}

/// Копии не нашлось, но одно место так и не ответило: программе говорят и об этом. «Копий нет» она приняла бы за ответ.
#[test]
fn a_program_is_told_about_silent_places() {
    let desk = Desk::of_service();
    desk.mark(1.0);
    let (slow, copy) = beside_a_hung_folder(&desk);
    fs::remove_file(copy).unwrap();
    let newest = || desk.act(OPEN, json!({ "copy": "newest" })).unwrap_err();
    let refused = newest();
    assert_eq!(
        refused.reason.as_deref(),
        Some(reasons::PROJECT_NO_KEPT_COPY)
    );
    assert_eq!(refused.details["silent_places"], 1);
    slow.while_it_is_read(|| ());
    assert!(!newest().details.contains_key("silent_places"));
}

/// Место ответило, а копия в нём не читается. Программе это говорят тем же числом: «копий нет» было бы неправдой.
#[test]
fn a_program_is_told_about_unread_copies() {
    let desk = Desk::of_service();
    let places = SafePlaces::within(desk.folder.path());
    desk.home.keep_copies_in(places.clone());
    desk.mark(1.0);
    let copy = desk.copy_is_due().unwrap();
    desk.home.let_go();
    let whole = fs::read(&copy).unwrap();
    fs::write(&copy, &whole[..60]).unwrap();
    let next = Desk::of_service();
    next.home.keep_copies_in(places);
    let newest = || next.act_as(next.owner, OPEN, json!({ "copy": "newest" }));
    assert_eq!(newest().unwrap_err().details["silent_places"], 1);
    fs::write(&copy, whole).unwrap();
    assert_eq!(newest().unwrap().get("silent_places"), None);
}

/// Диск под первым местом завис, и копия легла во второе. Первый проснулся и дописал ту же работу: она уже сбережена, и вторую такую же он
/// забирает. Иначе о ней никто бы не помнил, и её предлагали бы после любой новой записи.
#[test]
fn a_copy_that_came_late_is_taken_back() {
    let desk = Desk::of_service();
    let [own, shared] = ["own", "shared"].map(|name| {
        let folder = desk.file(name);
        fs::create_dir(&folder).unwrap();
        folder
    });
    let places = SafePlaces::of(Some(own.clone()), [shared]).that_live(Lifetime::Lasting);
    desk.home.keep_copies_in(places);
    desk.mark(1.0);
    let gate = Arc::<Gate>::default();
    let work = {
        let gate = gate.clone();
        Work::of(&desk.host, &desk.home).pausing_when_written(move || gate.first_waits())
    };
    let aside = desk.home.put_aside(work).unwrap();
    assert!(!aside.copy().path().starts_with(&own));
    gate.opens();
    let first = own.join(COPIES).join("Untitled.fcreator");
    until("порядка", || !first.exists());
    desk.home.let_go();
    assert_eq!(offered(&desk.home), [aside.copy().path()]);
}

/// Завис единственный диск: сберечь не вышло, так и сказали. Он проснулся, и копия всё-таки легла — теперь она у проекта одна из его копий, и с
/// записью в файл уходит, как они.
#[test]
fn a_late_copy_that_is_the_only_one_stays_and_is_remembered() {
    let desk = Desk::of_service();
    desk.home
        .keep_copies_in(SafePlaces::within(desk.folder.path()));
    desk.mark(1.0);
    let gate = Arc::<Gate>::default();
    let work = {
        let gate = gate.clone();
        Work::of(&desk.host, &desk.home).pausing_when_written(move || gate.first_waits())
    };
    assert_eq!(desk.home.put_aside(work).unwrap_err(), NotKept::TooSlow);
    gate.opens();
    let copy = desk.folder.file(COPIES).join("Untitled.fcreator");
    until("копии у проекта", || {
        desk.home
            .rescued_from()
            .is_some_and(|kept| kept.path() == copy)
    });
    desk.home.let_go();
    assert_eq!(offered(&desk.home), std::slice::from_ref(&copy));
    desk.act(SAVE_AS, json!({ "path": desk.file("film.fcreator") }))
        .unwrap();
    assert!(!copy.exists());
}

/// Ворота, у которых ждёт только первый.
#[derive(Default)]
struct Gate {
    came: AtomicU64,
    is_open: AtomicBool,
}

impl Gate {
    fn first_waits(&self) {
        if self.came.fetch_add(1, Ordering::AcqRel) == 0 {
            until("ворот", || self.is_open.load(Ordering::Acquire));
        }
    }

    fn opens(&self) {
        self.is_open.store(true, Ordering::Release);
    }
}

/// Копия, какой её оставил бы сбой: убрать её не успели.
pub(super) struct Survivor(PathBuf, Vec<u8>);

impl Survivor {
    pub(super) fn of(copy: &Path) -> Self {
        Self(copy.to_owned(), fs::read(copy).unwrap())
    }

    pub(super) fn path(&self) -> &Path {
        &self.0
    }

    pub(super) fn is_still_there(&self) {
        fs::write(&self.0, &self.1).unwrap();
    }
}

/// Работу отложили копией, продолжили и записали в файл, а убрать копию не успели: программу убили. Всё, что в ней есть, в файле уже лежит, и
/// предлагать старое поверх нового нельзя. А копию, в которой есть то, чего в файле нет, предлагают, как бы файл ни был свеж.
#[test]
fn a_copy_that_is_wholly_in_its_file_is_not_offered() {
    for is_in_file in [true, false] {
        let desk = Desk::of_service();
        let film = desk.file("film.fcreator");
        desk.act(SAVE_AS, json!({ "path": film })).unwrap();
        desk.home
            .keep_copies_in(SafePlaces::within(desk.folder.path()));
        desk.mark(1.0);
        let copy = match is_in_file {
            true => {
                let aside = desk.home.put_aside(Work::of(&desk.host, &desk.home));
                aside.unwrap().copy().path().to_owned()
            }
            // Копию оставили на потом, а файл открыли заново и ушли от него в другую сторону.
            false => {
                let again = json!({ "path": film, "unsaved": "keep_copy" });
                let opened = desk.act(OPEN, again).unwrap();
                PathBuf::from(opened["kept_copy"].as_str().unwrap())
            }
        };
        let survivor = Survivor::of(&copy);
        desk.mark(2.0);
        desk.act(SAVE, json!({})).unwrap();
        survivor.is_still_there();
        desk.home.let_go();
        let found = offered(&desk.home);
        match is_in_file {
            true => assert!(found.is_empty(), "старое поверх нового: {found:?}"),
            false => assert_eq!(found, [copy]),
        }
    }
}

/// Вся работа копии в файле, но отвечает его диск не сразу. Прибирают без человека и ждут дольше, чем при поиске: иначе о лишней копии спрашивали бы при каждом запуске.
#[test]
fn a_spare_copy_goes_even_when_its_file_answers_slowly() {
    let desk = Desk::of_service();
    let film = desk.file("film.fcreator");
    desk.act(SAVE_AS, json!({ "path": film })).unwrap();
    desk.home
        .keep_copies_in(SafePlaces::within(desk.folder.path()));
    desk.mark(1.0);
    let copy = desk.copy_is_due().unwrap();
    let survivor = Survivor::of(&copy);
    desk.act(SAVE, Value::Null).unwrap();
    survivor.is_still_there();
    desk.home.let_go();
    let places = desk.home.safe_places().that_answer(|_| {
        std::thread::sleep(Duration::from_millis(400));
        Lifetime::Lasting
    });
    desk.home.keep_copies_in(places.clone());
    assert!(offered(&desk.home).is_empty());
    places.wait_until_tidied();
    assert!(!copy.exists());
}

/// Закрытая папка: убрать из неё копию нельзя.
struct ClosedFolder {
    desk: Desk,
    last: LastSave,
    copy: PathBuf,
}

impl ClosedFolder {
    fn with_a_copy() -> Self {
        let desk = Desk::of_service();
        let [own, shared] = ["own", "shared"].map(|name| {
            let folder = desk.file(name);
            fs::create_dir(&folder).unwrap();
            folder
        });
        let places = SafePlaces::of(Some(own), [shared]).that_live(Lifetime::Lasting);
        desk.home.keep_copies_in(places);
        desk.mark(1.0);
        let mut last = last_save(&desk);
        let Ok(Kept::Aside { copy, .. }) = last.keep(PATIENCE, &|| false) else {
            panic!("копия не легла");
        };
        let closed = Self { desk, last, copy };
        closed.allows(0o500);
        closed
    }

    fn allows(&self, mode: u32) {
        use std::os::unix::fs::PermissionsExt as _;
        let folder = self.copy.parent().unwrap();
        fs::set_permissions(folder, fs::Permissions::from_mode(mode)).unwrap();
    }

    /// Человек увидел её в папке.
    fn is_told(&self) {
        self.desk.home.let_go();
        let shown = self.desk.home.left_over().0.copies.remove(0);
        self.desk.home.is_told_about(&shown);
        assert!(offered(&self.desk.home).is_empty());
    }

    /// Сколько всего помнят во временной папке.
    fn remembered_elsewhere(&self) -> usize {
        let shared = fs::read_dir(self.desk.file("shared")).unwrap();
        let ours = shared.map(|entry| entry.unwrap().path().join(COPIES));
        ours.map(|ours| fs::read_dir(ours).unwrap().count()).sum()
    }
}

/// Человек о копии знает или от неё отказался, а папка её закрыта. Ответ помнят в другом месте, и второй раз не спрашивают. Копии не стало — не стало и этой памяти.
#[test]
fn a_closed_folder_does_not_ask_the_same_again() {
    for is_discarded in [false, true] {
        let closed = ClosedFolder::with_a_copy();
        if is_discarded {
            closed.desk.home.is_closed(None, Left::Declined);
            assert!(offered(&closed.desk.home).is_empty());
        } else {
            closed.is_told();
        }
        assert_eq!(closed.remembered_elsewhere(), 1);
        closed.allows(0o700);
        fs::remove_file(&closed.copy).unwrap();
        assert!(closed.desk.home.safe_places().untold(&[]).is_empty());
        assert_eq!(closed.remembered_elsewhere(), 0, "о чём помнят?");
    }
}

/// Прежнюю копию из закрытой папки не убрать, а новая легла в другое место. От новой отказались — старую вместо неё не предлагают и в следующем запуске.
#[test]
fn an_older_copy_in_a_closed_folder_is_not_offered_instead() {
    let mut closed = ClosedFolder::with_a_copy();
    closed.desk.mark(2.0);
    let kept = closed.last.keep(PATIENCE, &|| false);
    assert!(matches!(kept, Ok(Kept::Aside { ref copy, .. }) if *copy != closed.copy));
    closed.is_told();
    closed.allows(0o700);
    assert!(closed.copy.exists());
}

/// О копии просили не говорить, а потом работа снова осталась только в ней. Тогда о ней спрашивают опять, где бы ни было записано обратное.
#[test]
fn a_copy_needed_again_is_asked_about_again() {
    let mut closed = ClosedFolder::with_a_copy();
    closed.is_told();
    let kept = closed.last.keep(PATIENCE, &|| false);
    closed.desk.home.let_go();
    let seen = offered(&closed.desk.home);
    closed.allows(0o700);
    assert!(matches!(kept, Ok(Kept::Aside { ref copy, .. }) if seen == std::slice::from_ref(copy)));
}
