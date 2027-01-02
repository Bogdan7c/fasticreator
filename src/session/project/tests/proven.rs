//! Копию убирают только по доказанному «эта работа лежит в файле на постоянном диске» либо по прямому слову человека «не сохранять». Всё прочее — испорченная отметка, сменённый
//! проект, закрытое окно, подменённый файл — копию оставляет, и её предложат.
use super::{copies::next_launch_after, *};
use std::{fs, sync::Mutex};

const THEIRS: &[u8] = b"an older version from the cloud";

/// Портит в файле один знак первой же отметки. Остальное в нём цело.
pub(super) fn spoil_the_first_mark(file: &Path) {
    let text = fs::read_to_string(file).unwrap();
    let opening = "\"opening\":\"";
    let at = text.replace(": ", ":").find(opening);
    assert!(
        at.is_some(),
        "отметок нет: {}",
        &text[..text.len().min(200)]
    );
    let start = text.find("\"opening\"").unwrap() + "\"opening\"".len();
    let digit = text[start..]
        .find(|sign: char| sign.is_ascii_hexdigit())
        .unwrap()
        + start;
    let spoilt = format!("{}z{}", &text[..digit], &text[digit + 1..]);
    fs::write(file, spoilt).unwrap();
}

/// Проект в файле открыли заново, поправили, и страховочная копия легла. Программу убили, а в копии испортился один знак её собственной отметки. Следующая за ней отметка, прошлого
/// открытия, в файле есть — но о новой правке это не говорит ничего.
#[test]
fn one_damaged_mark_makes_the_whole_copy_precious() {
    let desk = Desk::of_service();
    let film = desk.file("film.fcreator");
    let places = SafePlaces::within(desk.folder.path());
    desk.home.keep_copies_in(places.clone());
    desk.mark(1.0);
    desk.act(SAVE_AS, json!({ "path": film })).unwrap();
    desk.act(OPEN, json!({ "path": film })).unwrap();
    desk.mark(2.0);
    let marks = desk.markers();
    let copy = desk.copy_is_due().unwrap();
    desk.home.let_go();
    spoil_the_first_mark(&copy);
    for launch in 1..=2 {
        let offered = places.untold_now(std::slice::from_ref(&film));
        assert!(
            copy.exists(),
            "запуск {launch}: убрали единственное, что было"
        );
        assert_eq!(offered, std::slice::from_ref(&copy), "запуск {launch}");
    }
    // Её можно и открыть, и сохранить. Тогда она своё отслужила.
    let newest = json!({ "copy": "newest", "unsaved": "discard", "work": desk.work() });
    desk.act_as(desk.owner, OPEN, newest).unwrap();
    assert_eq!(desk.markers(), marks);
    desk.act(SAVE_AS, json!({ "path": desk.file("again.fcreator") }))
        .unwrap();
    assert!(!copy.exists(), "работа в файле, а копия так и лежит");
}

/// Что положить на место файла проекта, когда о его диске спросят в который раз.
static SWAPS: Mutex<Option<(usize, PathBuf)>> = Mutex::new(None);

fn lasts_and_swaps(_: &Path) -> Lifetime {
    let mut plan = SWAPS.lock().unwrap();
    if let Some((left, film)) = plan.as_mut() {
        *left -= 1;
        if *left == 0 {
            fs::write(film, THEIRS).unwrap();
            *plan = None;
        }
    }
    Lifetime::Lasting
}

/// Работа в файле, а копию убрать не успели: программу убили. Следующий запуск уже держит копию и ждёт, что скажет диск под файлом, а облако в это время возвращает на место файла
/// прежнюю версию. Копия теперь — последнее, что есть.
#[test]
fn a_file_replaced_during_the_last_question_about_its_disk_keeps_the_copy() {
    // Первый вопрос — издали, второй — когда копия уже в руках. Подменить могут посреди любого.
    for question in 1..=4 {
        let desk = Desk::of_service();
        let film = desk.file("film.fcreator");
        let places = SafePlaces::within(desk.folder.path());
        desk.home.keep_copies_in(places.clone());
        desk.mark(1.0);
        let marks = desk.markers();
        let copy = desk.copy_is_due().unwrap();
        let survivor = offered::Survivor::of(&copy);
        desk.act(SAVE_AS, json!({ "path": film })).unwrap();
        survivor.is_still_there();
        desk.home.let_go();
        *SWAPS.lock().unwrap() = Some((question, film.clone()));
        places
            .that_answer(lasts_and_swaps)
            .untold_now(std::slice::from_ref(&film));
        let was_asked = SWAPS.lock().unwrap().take().is_none();
        assert!(was_asked || question > 2, "{question}-й раз не спросили");
        let is_lost = was_asked && !copy.exists();
        assert!(!is_lost, "вопрос {question}: нет ни файла, ни копии");
        if copy.exists() {
            assert_eq!(markers_in(&copy), marks);
        }
    }
}

/// Работу просили отложить копией и открыть другой проект. Первая папка зависла, копия легла во вторую, проект сменили. Вторая копия пропала, а первая наконец легла: от этой
/// работы никто не отказывался, и о ней спросят.
#[test]
fn a_late_copy_of_a_project_that_was_put_aside_is_offered() {
    let desk = Desk::of_service();
    let [own, shared] = ["own", "shared"].map(|name| {
        let folder = desk.file(name);
        fs::create_dir(&folder).unwrap();
        folder
    });
    let places = SafePlaces::of(Some(own), [shared]).that_live(Lifetime::Lasting);
    desk.home.keep_copies_in(places.clone());
    desk.mark(1.0);
    let marks = desk.markers();
    let (open, gate) = std::sync::mpsc::channel::<()>();
    let (gate, came) = (Mutex::new(Some(gate)), AtomicBool::new(false));
    let work = Work::of(&desk.host, &desk.home).pausing_when_written(move || {
        // Ждёт только первый.
        if !came.swap(true, Ordering::AcqRel) {
            let gate = gate.lock().unwrap().take().unwrap();
            gate.recv().unwrap();
        }
    });
    let aside = desk.home.put_aside(work).unwrap();
    let second = aside.copy().path().to_owned();
    let blank = Next::New(Box::new(Project::new(Default::default())));
    desk.home.replace(&desk.host, blank, aside).unwrap();
    fs::remove_file(second).unwrap();
    open.send(()).unwrap();
    places.wait_for_late_copies();
    desk.home.wait_until_tidy();
    let offered = places.untold(&[]);
    assert_eq!(offered.len(), 1, "о последней копии не спросят");
    assert_eq!(markers_in(&offered[0]), marks);
}

/// Сохранили и тут же начали новый проект. Файл лежит в памяти, и копия на диске ждёт своего часа: «начать новый» — не отказ от работы.
#[test]
fn leaving_a_project_saved_in_memory_is_not_a_refusal() {
    let desk = Desk::of_service();
    let in_memory = desk.file("in-memory");
    fs::create_dir(&in_memory).unwrap();
    let places = SafePlaces::within(desk.folder.path());
    let places = places.that_answer(|folder| match folder.ends_with("in-memory") {
        true => Lifetime::UntilRestart,
        false => Lifetime::Lasting,
    });
    desk.home.keep_copies_in(places.clone());
    desk.mark(1.0);
    let marks = desk.markers();
    let copy = desk.copy_is_due().unwrap();
    let film = in_memory.join("film.fcreator");
    desk.act(SAVE_AS, json!({ "path": film })).unwrap();
    desk.act(NEW, json!({})).unwrap();
    assert!(places.untold(std::slice::from_ref(&film)).is_empty());
    fs::remove_file(&film).unwrap();
    assert_eq!(places.untold(&[film]), std::slice::from_ref(&copy));
    assert_eq!(markers_in(&copy), marks);
}

/// А отказ — это отказ: сказали «не сохранять», и ни прежняя копия, ни опоздавшая вопроса не стоят.
#[test]
fn a_refusal_covers_the_copies_that_come_later() {
    let desk = Desk::of_service();
    let places = SafePlaces::within(desk.folder.path());
    desk.home.keep_copies_in(places.clone());
    next_launch_after(&desk, 1.0);
    desk.mark(2.0);
    let late = Work::of(&desk.host, &desk.home);
    desk.act(NEW, json!({ "unsaved": "discard", "work": desk.work() }))
        .unwrap();
    let turn = late.turn;
    let copy = places.keep_calmly(late).unwrap();
    desk.home.is_kept_in(copy, turn);
    desk.home.wait_until_tidy();
    assert!(places.untold(&[]).is_empty(), "от этой работы отказались");
}
