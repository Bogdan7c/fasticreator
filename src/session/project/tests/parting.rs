//! Программа отвечает о несохранённом входом действия: записать, отложить копией, потерять. И открывает работу, оставшуюся с прошлого раза.
//! Что бы ни сломалось по дороге, прежний проект открыт и его работа цела.
use super::{meanwhile::BusyOnce, *};
use crate::session::project::slow_file::SlowFile;
use std::fs;

/// Служба с открытым `own.fcreator`, в котором после записи поставили ещё одну метку. Рядом лежит `other.fcreator` без меток, а для
/// копий есть своя папка.
struct Case {
    desk: Desk,
    own: PathBuf,
    other: PathBuf,
    places: SafePlaces,
    /// Сколько меток в файле. В проекте их на одну больше.
    marks: usize,
}

impl Case {
    fn new() -> Self {
        Self::of(Desk::of_service())
    }

    fn of(desk: Desk) -> Self {
        let [own, other] = ["own.fcreator", "other.fcreator"].map(|name| desk.file(name));
        save_document(&blank_project(), &other, &AtomicProjectWriter::new()).unwrap();
        desk.act(SAVE_AS, json!({ "path": own })).unwrap();
        let marks = desk.markers();
        desk.mark(1.0);
        let places = SafePlaces::within(&desk.folder.file("allowed/kept"));
        desk.home.keep_copies_in(places.clone());
        Self {
            desk,
            own,
            other,
            places,
            marks,
        }
    }

    /// То же, но за миг до замены проекта случится то, что положат в `edit`.
    fn edited_first() -> (Self, Arc<EditedFirst>) {
        let home = ProjectHome::default();
        let own = Arc::new(ReplacesItself::new(home.clone()));
        let edited = Arc::new(EditedFirst {
            next: own.clone(),
            edit: Mutex::default(),
        });
        let desk = Desk::with(home, edited.clone());
        own.serve(&desk.host);
        (Self::of(desk), edited)
    }

    fn open_other(&self, unsaved: &str) -> Result<Value, Refusal> {
        let input = json!({ "path": self.other, "unsaved": unsaved });
        self.desk.act(OPEN, input)
    }

    /// Открыт прежний проект, и работа при нём.
    fn assert_nothing_happened(&self) {
        assert_eq!(self.desk.home.path().as_ref(), Some(&self.own));
        assert_eq!(self.desk.markers(), self.marks + 1);
    }

    fn copies(&self) -> Vec<PathBuf> {
        self.places.untold(&[])
    }
}

fn blank_project() -> crate::model::project::Project {
    crate::session::project::desk::blank()
}

fn reason(done: Result<Value, Refusal>) -> String {
    done.unwrap_err().reason.unwrap().to_string()
}

#[test]
fn work_is_saved_before_another_project_takes_its_place() {
    for action in [OPEN, NEW] {
        let case = Case::new();
        let mut input = json!({ "unsaved": "save" });
        if action == OPEN {
            input["path"] = json!(case.other);
        }
        let done = case.desk.act(action, input).unwrap();
        assert_eq!(markers_in(&case.own), case.marks + 1);
        assert_eq!(case.desk.markers(), 0);
        assert!(done.get("kept_copy").is_none(), "{done}");
        assert_eq!(case.copies(), [] as [PathBuf; 0]);
    }
}

/// Открыть просят тот же файл, в который только что записали: открывается записанное, а не то, что лежало там до этого.
#[test]
fn saving_and_opening_the_same_file_loses_nothing() {
    let case = Case::new();
    let input = json!({ "path": case.own, "unsaved": "save" });
    case.desk.act(OPEN, input).unwrap();
    case.assert_nothing_happened();
    assert_eq!(case.desk.host.file_state(), FileState::Saved);
}

#[test]
fn what_cannot_be_saved_is_not_parted_with() {
    // Файл изменила другая программа.
    let case = Case::new();
    let theirs = fs::read(&case.other).unwrap();
    fs::write(&case.own, &theirs).unwrap();
    assert_eq!(
        reason(case.open_other("save")),
        reasons::FILE_CHANGED_OUTSIDE
    );
    case.assert_nothing_happened();
    assert_eq!(fs::read(&case.own).unwrap(), theirs);

    // Файла у проекта ещё нет.
    let desk = Desk::of_service();
    desk.mark(1.0);
    let marks = desk.markers();
    let input = json!({ "unsaved": "save" });
    assert_eq!(desk.refused(NEW, input), reasons::PROJECT_NOT_NAMED);
    assert_eq!(desk.markers(), marks);
}

#[test]
fn work_is_put_aside_and_the_file_is_left_alone() {
    let case = Case::new();
    let before = fs::read(&case.own).unwrap();
    let done = case.open_other("keep_copy").unwrap();
    assert_eq!(case.desk.markers(), 0);
    assert_eq!(case.desk.home.path().as_ref(), Some(&case.other));
    assert_eq!(fs::read(&case.own).unwrap(), before);
    // О копии человеку скажут при следующем запуске, а программа знает о ней уже сейчас.
    let [copy] = &case.copies()[..] else {
        panic!("копий должно быть ровно одна: {:?}", case.copies());
    };
    assert_eq!(done["kept_copy"], json!(copy));
    assert_eq!(markers_in(copy), case.marks + 1);
    // Терять нечего — и откладывать нечего.
    let done = case.desk.act(NEW, json!({ "unsaved": "keep_copy" }));
    assert!(done.unwrap().get("kept_copy").is_none());
    assert_eq!(case.copies().len(), 1);
}

/// Свой файл изменила другая программа. Чужую версию открывают, а своя ложится рядом — как отвечает на тот же вопрос человек.
#[test]
fn their_version_is_taken_and_ones_own_is_kept() {
    let case = Case::new();
    let theirs = fs::read(&case.other).unwrap();
    fs::write(&case.own, &theirs).unwrap();
    assert_eq!(
        case.desk.refused(SAVE, Value::Null),
        reasons::FILE_CHANGED_OUTSIDE
    );
    let input = json!({ "path": case.own, "unsaved": "keep_copy" });
    let done = case.desk.act(OPEN, input).unwrap();
    assert_eq!(case.desk.markers(), 0);
    assert_eq!(fs::read(&case.own).unwrap(), theirs);
    let copy = PathBuf::from(done["kept_copy"].as_str().unwrap());
    assert_eq!(markers_in(&copy), case.marks + 1);
}

#[test]
fn work_that_could_not_be_kept_is_not_parted_with() {
    // Копию положить некуда.
    let case = Case::new();
    case.desk.home.keep_copies_in(SafePlaces::default());
    fs::remove_file(&case.own).unwrap();
    let locked: fs::Permissions = std::os::unix::fs::PermissionsExt::from_mode(0o500);
    let folder = case.desk.file("");
    let usual = fs::metadata(&folder).unwrap().permissions();
    fs::set_permissions(&folder, locked).unwrap();
    let refusal = case.open_other("keep_copy").unwrap_err();
    fs::set_permissions(&folder, usual).unwrap();
    assert_eq!(refusal.reason.as_deref(), Some(reasons::FILE_NOT_WRITTEN));
    assert_eq!(refusal.field.as_deref(), Some("unsaved"));
    case.assert_nothing_happened();

    // Открывать нечего: файл не прочитался, и зря копию не кладут.
    let case = Case::new();
    fs::write(&case.other, "not a project").unwrap();
    assert_eq!(reason(case.open_other("keep_copy")), reasons::FILE_NOT_READ);
    case.assert_nothing_happened();
    assert_eq!(case.copies(), [] as [PathBuf; 0]);
}

/// Окно ответило «занято», когда копия уже легла. Программа повторяет, а работа ушла дальше — остаётся одна, последняя, и человек о ней
/// узнает. Не повторила — копия исчезнет, как только работа ляжет в свой файл.
#[test]
fn a_refused_change_leaves_no_heap_of_copies() {
    for is_repeated in [true, false] {
        let home = ProjectHome::default();
        let own = Arc::new(ReplacesItself::new(home.clone()));
        let desk = Desk::with(home, Arc::new(BusyOnce::before(own.clone())));
        own.serve(&desk.host);
        let case = Case::of(desk);
        let refused = case.open_other("keep_copy").unwrap_err();
        assert_eq!(refused.code, RefusalCode::Busy);
        case.assert_nothing_happened();
        assert_eq!(case.copies().len(), 1);
        if is_repeated {
            case.desk.mark(2.0);
            case.open_other("keep_copy").unwrap();
            assert_eq!(case.copies().len(), 1);
            assert_eq!(markers_in(&case.copies()[0]), case.marks + 2);
        } else {
            case.desk.act(SAVE, Value::Null).unwrap();
            assert_eq!(case.copies(), [] as [PathBuf; 0]);
        }
    }
}

/// Служба, у которой за миг до замены человек успевает сделать ещё одну правку.
struct EditedFirst {
    next: Arc<ReplacesItself>,
    edit: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl ReplacesProject for EditedFirst {
    fn replace(&self, next: Next, leaving: Leaving) -> Result<(), Refusal> {
        if let Some(edit) = self.edit.lock().unwrap().take() {
            edit();
        }
        self.next.replace(next, leaving)
    }
}

/// Копию стёрли в тот самый миг, когда проект уже меняли на другой: последняя сверка была до этого. Ответ называет не то место, где копия лежала, а то, где она лежит.
#[test]
fn a_copy_erased_during_the_replacement_is_laid_again() {
    let (case, edited) = Case::edited_first();
    let folder = case.desk.folder.file("allowed/kept/Unsaved projects");
    *edited.edit.lock().unwrap() = Some(Box::new(move || {
        let inside = fs::read_dir(folder).unwrap();
        let copy = inside
            .map(|entry| entry.unwrap().path())
            .find(|path| path.extension().is_some_and(|kind| kind == "fcreator"));
        fs::remove_file(copy.expect("копия уже должна лежать")).unwrap();
    }));
    let opened = case.open_other("keep_copy").unwrap();
    let kept = PathBuf::from(opened["kept_copy"].as_str().unwrap());
    assert_eq!(
        markers_in(&kept),
        case.marks + 1,
        "назвали то, чего уже нет"
    );
    assert_eq!(case.copies(), [kept]);
}

/// В копию легло не всё: правка вышла, пока её писали. Расстаются только с тем, что легло.
#[test]
fn an_edit_made_after_the_copy_is_not_lost() {
    let (case, edited) = Case::edited_first();
    let (session, owner) = (case.desk.session.clone(), case.desk.owner);
    *edited.edit.lock().unwrap() = Some(Box::new(move || {
        let at = Time::try_from_secs_f64(9.0).unwrap();
        let marker = EditorCommand::AddMarker { at };
        session.apply(owner, Place::MAIN, marker).unwrap();
    }));
    assert_eq!(
        reason(case.open_other("keep_copy")),
        reasons::PROJECT_UNSAVED
    );
    assert_eq!(case.desk.markers(), case.marks + 2);
}

/// Пока читали файл, человек открыл другой проект. Просили не о нём: его не трогают и копий его работы не кладут.
#[test]
fn a_project_opened_meanwhile_is_not_put_aside() {
    let case = Case::new();
    let film = SlowFile::at(
        case.desk.file("slow.fcreator"),
        fs::read(&case.other).unwrap(),
    );
    let input = json!({ "path": film.path, "unsaved": "keep_copy" });
    let refused = std::thread::scope(|scope| {
        let asking = scope.spawn(|| case.desk.refused(OPEN, input));
        film.while_it_is_read(|| {
            case.desk.person_starts_anew();
            case.desk.mark(5.0);
        });
        asking.join().unwrap()
    });
    assert_eq!(refused, reasons::PROJECT_REPLACED);
    assert_eq!(case.desk.markers(), 1);
    assert_eq!(case.copies(), [] as [PathBuf; 0]);
}

/// Работу, оставшуюся с прошлого раза, программа открывает сама, если владелец пустил её в ту папку. Дальше у копии обычная судьба: место
/// проекту дают заново, и тогда она исчезает.
#[test]
fn what_was_left_from_the_last_time_is_opened_by_a_program() {
    let case = Case::new();
    let newest = json!({ "copy": "newest" });
    assert_eq!(
        reason(case.desk.act(NEW, json!({ "unsaved": "refuse" }))),
        reasons::PROJECT_UNSAVED
    );
    let none = case.desk.act(OPEN, newest.clone()).unwrap_err();
    assert_eq!(none.code, RefusalCode::NotFound);
    assert_eq!(none.reason.as_deref(), Some(reasons::PROJECT_NO_KEPT_COPY));
    case.open_other("keep_copy").unwrap();

    // Программе, которой открыта только соседняя папка, чужую работу не показывают.
    let elsewhere = [case.desk.folder.file("elsewhere").display().to_string()];
    let grants = vec![
        grant(Right::ReadProject, &[]),
        grant(Right::EditDirectly, &[]),
        grant(Right::ReadFiles, &elsewhere),
    ];
    let stranger = join(&case.desk.host, "stranger", grants);
    let refused = case.desk.act_as(stranger, OPEN, newest.clone());
    assert_eq!(refused.unwrap_err().missing_right, Some(Right::ReadFiles));

    case.desk.act(OPEN, newest.clone()).unwrap();
    assert_eq!(case.desk.markers(), case.marks + 1);
    assert_eq!(
        case.desk.refused(SAVE, Value::Null),
        reasons::PROJECT_NOT_NAMED
    );
    let saved = case.desk.file("saved.fcreator");
    case.desk.act(SAVE_AS, json!({ "path": saved })).unwrap();
    assert_eq!(markers_in(&saved), case.marks + 1);
    assert_eq!(case.copies(), [] as [PathBuf; 0]);
    assert_eq!(
        reason(case.desk.act(OPEN, newest)),
        reasons::PROJECT_NO_KEPT_COPY
    );
}

/// Сберечь работу — значит записать её на диск, и без права записывать этого не делают.
#[test]
fn keeping_the_work_takes_the_right_to_save() {
    let case = Case::new();
    let inside = [case.desk.file("").display().to_string()];
    let grants = vec![
        grant(Right::ReadProject, &[]),
        grant(Right::EditDirectly, &[]),
        grant(Right::ReadFiles, &inside),
    ];
    let reader = join(&case.desk.host, "reader", grants);
    for unsaved in ["save", "keep_copy"] {
        let path = &case.other;
        for (action, input) in [
            (OPEN, json!({ "path": path, "unsaved": unsaved })),
            (NEW, json!({ "unsaved": unsaved })),
        ] {
            let refused = case.desk.act_as(reader, action, input).unwrap_err();
            assert_eq!(refused.missing_right, Some(Right::SaveProject), "{unsaved}");
        }
    }
    case.assert_nothing_happened();
    assert_eq!(markers_in(&case.own), case.marks);
}

#[test]
fn exactly_one_thing_is_opened() {
    let case = Case::new();
    for input in [json!({}), json!({ "path": case.other, "copy": "newest" })] {
        let refused = case.desk.act(OPEN, input).unwrap_err();
        assert_eq!(refused.code, RefusalCode::Malformed);
        assert_eq!(refused.field.as_deref(), Some("path"));
    }
}

/// Метку поставили и отменили: терять нечего, но её номер программы уже видели. Открыли файл заново — новой метке он не достаётся.
#[test]
fn a_number_once_given_is_not_given_again() {
    let desk = Desk::of_service();
    let film = desk.file("film.fcreator");
    desk.act(SAVE_AS, json!({ "path": film })).unwrap();
    let ids = |desk: &Desk| {
        let view = desk.session.view(desk.owner).unwrap();
        let ids = view.confirmed.markers().iter().map(|marker| marker.id());
        ids.collect::<Vec<_>>()
    };
    let known = ids(&desk);
    desk.mark(1.0);
    let given = ids(&desk).into_iter().find(|id| !known.contains(id));
    desk.session.undo(desk.owner).unwrap();
    assert_eq!(desk.host.file_state(), FileState::Saved);
    desk.act(OPEN, json!({ "path": film })).unwrap();
    desk.mark(2.0);
    assert!(given.is_some() && !ids(&desk).contains(&given.unwrap()));
}
