//! Файл поверх прежнего: чьё нужно согласие, что с ним бывает и чем кончается замена.
use super::{
    drafts::{self, FileSeen},
    drafts_kept::marks,
    endings::Place,
    *,
};

/// Готового всё ещё ждут.
pub(super) const AWAITED: &drafts::LastWord<'static> = &|| Ok(());

/// Чем кончился переезд, словами отказа.
pub(super) fn told<T>(outcome: Result<T, kernel::NotPublished>) -> Result<T, Refusal> {
    outcome.map_err(|why| match why {
        kernel::NotPublished::Refused(refusal) => refusal,
        other => panic!("{other:?}"),
    })
}

fn replacing(place: &Place) -> Bench {
    let gate = Gate::default();
    gate.open();
    Bench::serving(Arc::new(Of(Replacing(gate, Default::default()))), |tools| {
        tools.drafts = place.book();
    })
}

/// Заменяют только с согласия, и согласие — на тот файл, который человек видел. Просьба ждала очереди или файл писали, а прежний тем временем поправили, стёрли или
/// положили другой — чужое цело, а черновика не остаётся. Права заменённого прежние.
#[test]
fn only_the_file_agreed_on_is_replaced() {
    type Meanwhile = fn(&std::path::Path);
    let edited: Meanwhile = |place| std::fs::write(place, "edited").unwrap();
    let moved_over: Meanwhile = |place| {
        let other = place.with_extension("other");
        std::fs::write(&other, "other").unwrap();
        std::fs::rename(other, place).unwrap();
    };
    let gone: Meanwhile = |place| std::fs::remove_file(place).unwrap();
    let cases = [
        (None, "new"),
        (Some(edited), "edited"),
        (Some(moved_over), "other"),
        (Some(gone), ""),
    ];
    // Файл меняют, пока просьба ждёт очереди, или уже при написанном черновике.
    for (case, (meanwhile, expected)) in cases.into_iter().enumerate() {
        for is_waiting in [true, false] {
            let place = Place::new(&format!("over-{case}-{is_waiting}"));
            let book = place.book();
            let target = place.piece(1);
            std::fs::write(&target, "former").unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                let private = std::fs::Permissions::from_mode(0o600);
                std::fs::set_permissions(&target, private).unwrap();
            }
            let agreed = FileSeen::at(&target).unwrap();
            let change = || meanwhile.iter().for_each(|change| change(&target));
            if is_waiting {
                change();
            }
            let draft = book.draft_over(target.clone(), agreed, None).unwrap();
            std::fs::write(draft.path(), "new").unwrap();
            if !is_waiting {
                change();
            }
            match drafts::publish_over(draft.seal().unwrap(), || Ok(()), AWAITED) {
                // Даже брошенный остаётся: прежнего не вернуть, и убрать его значило бы оставить человека ни с чем.
                Ok(replaced) => {
                    assert!(meanwhile.is_none(), "случай {case}");
                    assert_eq!(replaced.warning(), None);
                }
                Err(why) => {
                    let kernel::NotPublished::Refused(refusal) = why else {
                        panic!("случай {case}: {why:?}");
                    };
                    assert!(meanwhile.is_some(), "случай {case}: {refusal:?}");
                    assert_eq!(reason(&refusal), reasons::PLACE_TAKEN);
                    // С этим видом можно согласиться и попросить снова.
                    let lies = refusal.details["lies"].clone();
                    let lies = serde_json::from_value::<Option<FileSeen>>(lies).unwrap();
                    assert_eq!(lies, FileSeen::at(&target));
                }
            }
            let left = std::fs::read_to_string(&target).unwrap_or_default();
            assert_eq!(left, expected, "случай {case}");
            #[cfg(unix)]
            if meanwhile.is_none() {
                use std::os::unix::fs::PermissionsExt as _;
                let mode = std::fs::metadata(&target).unwrap().permissions().mode();
                assert_eq!(mode & 0o777, 0o600, "права стали другими");
            }
            let files = usize::from(!expected.is_empty());
            assert_eq!((place.files().len(), marks(&place)), (files, 0));
        }
    }
}

/// Служба, которая кладёт файл поверх лежащего: `place` — куда, `agreed` — вид, на который согласились, `greedy` — положить ли рядом ещё один, `sly` — просят не заменять, а
/// служба пробует всё равно.
struct Replacing(Gate, OnInputs);

/// Что случается каждый раз, когда спрашивают её входы: так монтаж правят наперегонки с ней.
type OnInputs = Arc<Mutex<Option<Box<dyn Fn() + Send>>>>;

impl craft::Craft for Replacing {
    type Input = ReplacingInput;
    type Errand = ReplacingInput;

    fn described(&self) -> craft::Described {
        craft::Described {
            id: "file.replace",
            summary: "Заменяет файл.",
            ..Listening.described()
        }
    }

    fn order(
        &self,
        input: ReplacingInput,
        asking: &Asking<'_>,
    ) -> Result<craft::Ordered<ReplacingInput>, Refusal> {
        Ok(craft::Ordered::about(asking.frozen()?, input))
    }

    /// Сама она ни за что не берётся.
    fn will_not_retry(&self, _: &str, _: &tools::Memory, _: &Refusal) {}

    fn inputs(&self, _: &ReplacingInput, _: &Project, _: &Knowledge) -> craft::Inputs {
        self.1.lock().unwrap().iter().for_each(|happens| happens());
        craft::Inputs::none("ей нечего читать")
    }

    fn make(
        &self,
        errand: &ReplacingInput,
        underway: &underway::Underway<'_>,
    ) -> Result<craft::Made, Refusal> {
        // Просьба стояла в очереди.
        self.0.pass();
        let place = errand.place.clone();
        let told = serde_json::Map::new();
        if errand.agreed.is_none() {
            let draft = underway.draft(drafts::Place::Exactly(place.clone()))?;
            std::fs::write(draft.path(), "new").unwrap();
            let file = draft.seal()?;
            if !errand.sly {
                return Ok(craft::Made::told(told).with_files([file]));
            }
            // Отказ называет вид лежащего: чем не согласие?
            let refusal = underway.publish(vec![file]).unwrap_err();
            assert!(refusal.details["lies"].is_string());
        }
        let draft = underway.draft_over(place)?;
        std::fs::write(draft.path(), "new").unwrap();
        let made = craft::Made::replacing(told, draft.seal()?);
        if !errand.greedy {
            return Ok(made);
        }
        let beside = drafts::Place::Exactly(errand.place.with_extension("beside"));
        let beside: drafts::Ready = underway.draft(beside)?.seal()?;
        Ok(made.with_files([beside]))
    }

    fn trial(&self) -> proof::Trial {
        // Подстава: её саму не проверяют.
        proof::Trial::StandIn
    }
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
struct ReplacingInput {
    place: std::path::PathBuf,
    #[serde(default)]
    agreed: Option<FileSeen>,
    #[serde(default)]
    greedy: bool,
    #[serde(default)]
    sly: bool,
}

/// Рядом с заменой служба просит положить ещё один файл. Не вышел бы он — прежнего было бы уже не вернуть, поэтому такая просьба кончается, пока на диске ничего не
/// тронуто. Правку рядом с заменой не собрать вовсе: поля [`craft::Made`] закрыты.
#[test]
fn nothing_goes_beside_a_replacement() {
    let place = Place::new("greedy");
    let target = place.piece(1);
    std::fs::write(&target, "former").unwrap();
    let gate = Gate::default();
    gate.open();
    let bench = Bench::serving(Arc::new(Of(Replacing(gate, Default::default()))), |tools| {
        tools.drafts = place.book();
    });
    let agreed = FileSeen::agreed_by_person(&target);
    let input = json!({ "place": target, "agreed": agreed, "greedy": true });
    let job = bench.orders(bench.owner, "file.replace", input);
    assert_eq!(why(&bench.ended(job)), reasons::CRASHED);
    bench.quiet("file.replace");
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "former");
    assert_eq!(place.files(), ["film.1.dat"]);
}

/// Файл уже заменён, а монтаж правят и правят: сценарий или другой клиент. Прежнего файла не вернуть, поэтому и отказывать не в чем: работа готова, и рассказ о ней цел.
#[test]
fn a_replaced_file_is_told_about_whatever_happens_next() {
    let place = Place::new("replaced-in-a-storm");
    let target = place.piece(1);
    std::fs::write(&target, "former").unwrap();
    let gate = Gate::default();
    gate.open();
    let storm = OnInputs::default();
    let service = Replacing(gate, Arc::clone(&storm));
    let bench = Bench::serving(Arc::new(Of(service)), |tools| {
        tools.drafts = place.book();
    });
    let (host, owner, seen) = (bench.host.clone(), bench.owner, target.clone());
    let turn = AtomicU64::new(0);
    *storm.lock().unwrap() = Some(Box::new(move || {
        if std::fs::read_to_string(&seen).unwrap() != "new" {
            return;
        }
        let second = turn.fetch_add(1, Ordering::SeqCst).cast_signed() + 1;
        let at = Time::from_ticks(second * crate::model::time::TICKS_PER_SECOND);
        let command = EditorCommand::AddMarker { at };
        let place = crate::model::project::Place::MAIN;
        host.session().apply(owner, place, command).unwrap();
    }));
    let input = json!({ "place": target, "agreed": FileSeen::at(&target) });
    let job = bench.orders(bench.owner, "file.replace", input);
    let state = bench.ended(job);
    storm.lock().unwrap().take();
    assert!(
        matches!(state, JobState::Done { result: Some(_) }),
        "{state:?}"
    );
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "new");
}

/// Вся дорога согласия. Просьба без него — отказ, а в нём вид лежащего. Согласились, а пока просьба стояла в очереди, файл стал другим — снова отказ, и чужое цело.
/// Согласились на то, что лежит, — заменён.
#[test]
fn consent_belongs_to_the_file_that_was_seen() {
    let place = Place::new("consent");
    let target = place.piece(1);
    std::fs::write(&target, "former").unwrap();
    let mut agreed = Value::Null;
    for step in 0..3 {
        let gate = Gate::default();
        let own = gate.clone();
        let bench = Bench::serving(Arc::new(Of(Replacing(own, Default::default()))), |tools| {
            tools.drafts = place.book();
        });
        let input = json!({ "place": target, "agreed": agreed });
        let job = bench.orders(bench.owner, "file.replace", input);
        gate.wait_for_work();
        if step == 1 {
            std::fs::write(&target, "edited by hand").unwrap();
        }
        gate.open();
        let state = bench.ended(job);
        if step == 2 {
            assert!(matches!(state, JobState::Done { .. }), "{state:?}");
            assert_eq!(std::fs::read_to_string(&target).unwrap(), "new");
            continue;
        }
        assert_eq!(why(&state), reasons::PLACE_TAKEN);
        let expected = ["former", "edited by hand"][step];
        assert_eq!(std::fs::read_to_string(&target).unwrap(), expected);
        let JobState::Failed { refusal } = state else {
            unreachable!()
        };
        agreed = refusal.details["lies"].clone();
        assert!(agreed.is_string(), "{refusal:?}");
    }
    assert_eq!(place.files(), ["film.1.dat"]);
}

/// Согласие даёт заказчик, а не служба. Не просили заменять — вид лежащего, который она узнала из отказа, ничего не решает; согласились на другой файл — тоже, хотя бы внутри лежало то
/// же самое. Тот же вид, попавший в любое другое поле просьбы, — не согласие: его там могли переписать из отказа. Чужое цело.
#[test]
fn a_service_never_agrees_for_the_customer() {
    let place = Place::new("sly");
    let bench = replacing(&place);
    let (target, other) = (place.piece(1), place.piece(2));
    for path in [&target, &other] {
        std::fs::write(path, "former").unwrap();
    }
    let asks = [
        json!({ "place": target, "sly": true }),
        json!({ "place": target, "agreed": FileSeen::at(&other) }),
        json!({ "place": target, "agreed": "former" }),
        json!({ "place": target, "sly": true, "note": FileSeen::at(&target) }),
        json!({ "place": target, "sly": true, "options": { "agreed": FileSeen::at(&target) } }),
        json!({ "place": target, "sly": true, "notes": [FileSeen::at(&target)] }),
    ];
    for input in asks {
        let job = bench.orders(bench.owner, "file.replace", input);
        assert_eq!(why(&bench.ended(job)), reasons::PLACE_TAKEN);
        bench.quiet("file.replace");
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "former");
    }
    assert_eq!(place.files(), ["film.1.dat", "film.2.dat"]);
}

/// Соглашаются об одном и том же месте, как бы его ни назвали: окно знает путь из диалога, а служба — куда он ведёт на самом деле.
#[cfg(unix)]
#[test]
fn consent_names_the_place_and_not_the_path() {
    let place = Place::new("one-place");
    std::fs::create_dir_all(place.folder()).unwrap();
    let target = place.piece(1);
    std::fs::write(&target, "former").unwrap();
    let link = place.folder().join("link");
    std::os::unix::fs::symlink(place.folder(), &link).unwrap();
    let by_link = link.join(target.file_name().unwrap());
    assert_eq!(FileSeen::agreed_by_person(&by_link), FileSeen::at(&target));
    // Второе имя того же файла — уже другое место.
    let twin = place.piece(2);
    std::fs::hard_link(&target, &twin).unwrap();
    assert_ne!(FileSeen::at(&twin), FileSeen::at(&target));
}

/// Файл заменён, а папка своей записи не подтвердила. Прежнего уже нет, поэтому работа готова, а о сомнении сказано в её итоге.
#[cfg(unix)]
#[test]
fn a_replacement_the_disk_did_not_confirm_is_still_done() {
    use std::os::unix::fs::PermissionsExt as _;
    let place = Place::new("unconfirmed");
    let bench = replacing(&place);
    let target = place.piece(1);
    std::fs::write(&target, "former").unwrap();
    let agreed = FileSeen::at(&target);
    let shut = |mode| {
        let shut = std::fs::Permissions::from_mode(mode);
        std::fs::set_permissions(place.folder(), shut).unwrap();
    };
    // Писать в папку можно, а открыть её саму, чтобы дождаться записи, — нет.
    shut(0o300);
    if std::fs::File::open(place.folder()).is_ok() {
        // Администратору открыто всё.
        return shut(0o700);
    }
    let input = json!({ "place": target, "agreed": agreed });
    let job = bench.orders(bench.owner, "file.replace", input);
    let state = bench.ended(job);
    bench.quiet("file.replace");
    shut(0o700);
    let JobState::Done { result: Some(told) } = state else {
        panic!("прежнего файла нет, а сказано: {state:?}");
    };
    assert_eq!(told["warning"]["reason"], reasons::REPLACEMENT_UNCONFIRMED);
    assert!(told["warning"]["why"].is_string());
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "new");
}
