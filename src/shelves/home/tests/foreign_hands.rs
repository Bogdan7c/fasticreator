//! Рядом с полкой работает тот, кто замков не знает: облако, файловый менеджер, рука человека. Его файлов полка не затирает и не уносит.
use super::*;
use crate::{
    model::{
        project::{ClipSpec, LinkPolicy, Project, TrackKind},
        time::{Time, TimeRange},
    },
    test_support::DirectEdits as _,
};
use std::sync::atomic::{AtomicBool, Ordering};

/// Графика с одним титром.
fn graphic(text: &str) -> Project {
    let mut project = Project::new(Default::default());
    let range = TimeRange::new(Time::ZERO, Time::try_from_secs_f64(2.0).unwrap()).unwrap();
    let track = project.add_track(TrackKind::Text, "");
    let title = ClipSpec::text("Name", text, range);
    let title = project.add_clip(track, title).unwrap();
    let folded = project.fold_into_compound(&[title], LinkPolicy::PreserveLinks);
    let clip = folded.unwrap().clips[0];
    project.parcel_of(clip, &Default::default()).unwrap()
}

fn template(name: &str, text: &str, if_taken: IfTaken) -> Deed {
    Deed::Put {
        item: named(name),
        content: Box::new(Content::Template(graphic(text))),
        if_taken,
    }
}

fn templates(home: &ShelvesHome) -> Vec<String> {
    let seen = home.shown(ShelfName::Templates).contents;
    seen.templates.all.iter().map(|own| own.place()).collect()
}

/// Кладёт `foreign` на место `place`, как только рядом с ним появился черновик, — в самый неудачный миг: место уже выбрали, а готового
/// файла на нём ещё нет. `false` — не успел.
fn squat_when_a_draft_appears(place: &Path, foreign: &[u8], is_over: &AtomicBool) -> bool {
    let folder = place.parent().unwrap();
    let is_draft = |entry: std::io::Result<fs::DirEntry>| {
        let name = entry.unwrap().file_name().to_string_lossy().into_owned();
        // Замок папки — тоже скрытый файл.
        name.ends_with(".part") || name.ends_with(".tmp") || name.starts_with(".flare")
    };
    while !is_over.load(Ordering::Acquire) {
        if fs::read_dir(folder).is_ok_and(|mut all| all.any(is_draft)) {
            let file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(place);
            let put = file.and_then(|mut file| std::io::Write::write_all(&mut file, foreign));
            return put.is_ok();
        }
    }
    false
}

/// Место было свободно, когда его выбирали, а в миг переезда уже занято: чужой файл цел, что бы полка туда ни клала.
#[test]
fn a_file_that_appeared_meanwhile_is_never_replaced() {
    const FOREIGN: &[u8] = b"from the cloud";
    let source = TempDir::new("shelves-squat-source");
    // Файл побольше: пока его пишут, облако успевает.
    let mut font = lettering::DEFAULT_FONT.to_vec();
    font.resize(24 << 20, 0);
    let table = format!("{CUBE}{}", "# слова автора\n".repeat(400_000));
    fs::write(source.file("mono.ttf"), &font).unwrap();
    fs::write(source.file("Warm.cube"), &table).unwrap();
    // Облаку нужно успеть к каждой из трёх полок, и не раз.
    let mut squatted = [0; 3];
    let until = std::time::Instant::now() + Duration::from_secs(20);
    let mut round = 0;
    while squatted.iter().any(|times| *times < 3) && std::time::Instant::now() < until {
        round += 1;
        let folder = TempDir::new("shelves-squat");
        let home = ShelvesHome::in_folder(folder.path());
        let own = folder.file("data");
        let out = folder.file("out");
        fs::create_dir(&out).unwrap();
        let export = Deed::Export {
            what: Exported::Item {
                shelf: ShelfName::Luts,
                item: named("Warm.cube"),
            },
            into: out.clone(),
        };
        let deeds = [
            (
                own.join("effects/Warm.cube"),
                import(ShelfName::Luts, source.file("Warm.cube"), IfTaken::Refuse),
            ),
            (
                own.join("fonts/mono.ttf"),
                import(ShelfName::Fonts, source.file("mono.ttf"), IfTaken::Refuse),
            ),
            (out.join("Warm.cube"), export),
        ];
        for ((place, deed), squatted) in deeds.into_iter().zip(&mut squatted) {
            fs::create_dir_all(place.parent().unwrap()).unwrap();
            if !own.join("effects/Warm.cube").exists() && place.starts_with(&out) {
                fs::write(own.join("effects/Warm.cube"), &table).unwrap();
            }
            home.look_now();
            let is_over = AtomicBool::new(false);
            let (done, was_put) = std::thread::scope(|scope| {
                let cloud = scope.spawn(|| squat_when_a_draft_appears(&place, FOREIGN, &is_over));
                let done = act(&home, deed);
                is_over.store(true, Ordering::Release);
                (done, cloud.join().unwrap())
            });
            if was_put {
                *squatted += 1;
                let left = fs::read(&place).unwrap();
                assert!(left == FOREIGN, "{round}: затёрт {}", place.display());
                // Отказ или соседнее имя — но не успех на чужом месте.
                let is_honest = match &done {
                    Err(NotDone::Taken(_)) => true,
                    Ok(done) => match &done.also {
                        Also::Place(own) => *own != place,
                        _ => done
                            .item
                            .as_ref()
                            .is_some_and(|item| item.name != "mono.ttf"),
                    },
                    Err(_) => false,
                };
                assert!(is_honest, "{round}: {done:?}");
            }
        }
    }
    assert!(
        squatted.iter().all(|times| *times > 0),
        "облако не успело, и проверять было нечего: {squatted:?}"
    );
}

/// То же с папкой: переименование молча заменило бы чужую пустую папку. Щель здесь между двумя соседними вызовами, поэтому попадают в неё
/// числом: облако каждый раз опаздывает по-разному.
#[test]
fn a_folder_that_appeared_meanwhile_is_never_replaced() {
    let files = sample_files();
    let folder = TempDir::new("shelves-squat-folder");
    let mut squatted = 0;
    let until = std::time::Instant::now() + Duration::from_secs(4);
    for round in (0..).take_while(|_| std::time::Instant::now() < until) {
        let shelf = folder.file(&round.to_string());
        fs::create_dir(&shelf).unwrap();
        let place = shelf.join("flare");
        let is_over = AtomicBool::new(false);
        let (put, was_put) = std::thread::scope(|scope| {
            let cloud = scope.spawn(|| {
                while !is_over.load(Ordering::Acquire) {
                    // Черновик дописан: сейчас ему выберут место.
                    let mut all = fs::read_dir(&shelf).unwrap().flatten();
                    let is_ready = all.any(|draft| {
                        let files = fs::read_dir(draft.path());
                        files.is_ok_and(|files| files.count() > sample_files().shaders.len())
                    });
                    if is_ready {
                        (0..round % 400).for_each(|_| std::hint::spin_loop());
                        return fs::create_dir(&place).is_ok();
                    }
                }
                false
            });
            let put = crate::effect_library::put_effect_folder(&shelf, "flare", &files);
            is_over.store(true, Ordering::Release);
            (put, cloud.join().unwrap())
        });
        if was_put {
            squatted += 1;
            assert_eq!(put.unwrap(), shelf.join("flare-2"), "{round}");
            assert_eq!(
                fs::read_dir(&place).unwrap().count(),
                0,
                "чужая папка пуста"
            );
        }
        fs::remove_dir_all(&shelf).unwrap();
    }
    assert!(
        squatted > 0,
        "облако ни разу не успело, и проверять было нечего"
    );
}

/// Шаблон прежнего имени программы и шаблон, который назвали его полным именем: на полке это двое, и правят того, кого назвали.
#[test]
fn two_templates_never_answer_to_one_name() {
    let folder = TempDir::new("shelves-namesakes");
    let home = ShelvesHome::in_folder(folder.path());
    let shelf = folder.file("data/templates");
    for (name, text) in [("First", "one"), ("Second", "two")] {
        act(&home, template(name, text, IfTaken::Refuse)).unwrap();
    }
    let [old, new] =
        ["A.fcuttemplate", "A.fcuttemplate.fcreatortemplate"].map(|name| shelf.join(name));
    fs::rename(shelf.join("First.fcreatortemplate"), &old).unwrap();
    fs::rename(shelf.join("Second.fcreatortemplate"), &new).unwrap();
    home.look_now();
    let names = templates(&home);
    assert_eq!(names.len(), 2);
    assert_ne!(names[0], names[1], "имена разные");
    let kept = [fs::read(&old).unwrap(), fs::read(&new).unwrap()];
    let seen = home.seen();
    let place = |path: &Path| {
        let mut all = seen.contents.templates.all.iter();
        all.find(|own| own.path == path).unwrap().place()
    };
    // Новое издание второго: первый не тронут.
    let done = act(&home, template(&place(&new), "three", IfTaken::Replace)).unwrap();
    assert_eq!(done.item, Some(named(place(&new))));
    assert_eq!(fs::read(&old).unwrap(), kept[0], "заменён не тот");
    assert_ne!(fs::read(&new).unwrap(), kept[1]);
    // Версия второго сменилась, а первого — нет: убирают его по старой.
    let order = Order {
        deed: remove(ShelfName::Templates, &place(&old)),
        expected: Some(seen.version),
    };
    act(&home, order).unwrap();
    assert!(!old.exists() && new.exists());
    assert_eq!(templates(&home), [place(&new)]);
}

/// Сосед заменил шаблон только что, и полка этого ещё не видела. Убирают и переименовывают то, что видели, а не чужое новое издание.
#[test]
fn a_template_replaced_a_moment_ago_is_left_where_it_is() {
    let folder = TempDir::new("shelves-late-template");
    let home = ShelvesHome::in_folder(folder.path());
    act(&home, template("Plate", "one", IfTaken::Refuse)).unwrap();
    act(&home, template("Theirs", "two", IfTaken::Refuse)).unwrap();
    home.look_now();
    let expected = Some(home.seen().version);
    let place = folder.file("data/templates").join("Plate.fcreatortemplate");
    let theirs = fs::read(
        folder
            .file("data/templates")
            .join("Theirs.fcreatortemplate"),
    )
    .unwrap();
    let rename = Deed::Rename {
        shelf: ShelfName::Templates,
        item: named("Plate"),
        to: "Other".to_owned(),
        if_taken: IfTaken::Refuse,
    };
    for deed in [
        remove(ShelfName::Templates, "Plate"),
        rename,
        template("Plate", "three", IfTaken::Replace),
    ] {
        // Замена такая же, как у нас: новый файл встаёт на место прежнего.
        let draft = folder.file("cloud");
        fs::write(&draft, &theirs).unwrap();
        fs::rename(&draft, &place).unwrap();
        let refused = act(
            &home,
            Order {
                deed: deed.clone(),
                expected,
            },
        );
        assert!(
            matches!(&refused, Err(NotDone::MovedOn { item, .. }) if item.name == "Plate"),
            "{deed:?}: {refused:?}"
        );
        assert_eq!(fs::read(&place).unwrap(), theirs, "чужое издание на месте");
        let removed = folder.file("data/templates").join("Removed");
        assert!(!removed.exists(), "и не унесено");
    }
    // Увидев новое издание, его уже можно убрать.
    home.look_now();
    let order = Order {
        deed: remove(ShelfName::Templates, "Plate"),
        expected: Some(home.seen().version),
    };
    act(&home, order).unwrap();
    assert!(!place.exists());
}

/// Полка шаблонов говорит, что умеет заменять, и при добавлении файла тоже.
#[test]
fn an_imported_template_replaces_when_it_is_told_to() {
    let folder = TempDir::new("shelves-import-replace");
    let home = ShelvesHome::in_folder(folder.path());
    act(&home, template("Plate", "one", IfTaken::Refuse)).unwrap();
    act(&home, template("Source", "two", IfTaken::Refuse)).unwrap();
    let shelf = folder.file("data/templates");
    let sent = folder.file("sent").join("Plate.fcreatortemplate");
    fs::create_dir(folder.file("sent")).unwrap();
    fs::rename(shelf.join("Source.fcreatortemplate"), &sent).unwrap();
    home.look_now();
    let from = |choice| import(ShelfName::Templates, sent.clone(), choice);
    let refused = act(&home, from(IfTaken::Refuse));
    assert_eq!(refused, Err(NotDone::Taken(named("Plate"))));
    let done = act(&home, from(IfTaken::Replace)).unwrap();
    assert_eq!((done.item, done.is_changed), (Some(named("Plate")), true));
    let place = shelf.join("Plate.fcreatortemplate");
    assert_eq!(fs::read(&place).unwrap(), fs::read(&sent).unwrap());
    assert_eq!(templates(&home), ["Plate"]);
    let again = act(&home, from(IfTaken::Replace)).unwrap();
    assert!(!again.is_changed, "повтор ничего не меняет");
}

/// Присланный файл заменяет только того, под чьим именем ляжет сам. Похожее имя — не то же самое.
#[test]
fn an_imported_template_never_replaces_a_look_alike() {
    let folder = TempDir::new("shelves-look-alike");
    let home = ShelvesHome::in_folder(folder.path());
    let shelf = folder.file("data/templates");
    for (name, text) in [("Old", "one"), ("First", "two"), ("Second", "three")] {
        act(&home, template(name, text, IfTaken::Refuse)).unwrap();
    }
    let former = shelf.join("A.fcuttemplate");
    fs::rename(shelf.join("Old.fcreatortemplate"), &former).unwrap();
    fs::create_dir(folder.file("sent")).unwrap();
    let [first, second] = ["First", "Second"].map(|name| {
        let sent = folder.file("sent").join(format!("{name}.fcreatortemplate"));
        fs::rename(shelf.join(format!("{name}.fcreatortemplate")), &sent).unwrap();
        fs::read(sent).unwrap()
    });
    home.look_now();
    let kept = fs::read(&former).unwrap();
    let long = "A.fcuttemplate.fcreatortemplate";
    let sent = folder.file("sent").join(long);
    for content in [&first, &second] {
        fs::write(&sent, content).unwrap();
        let import = import(ShelfName::Templates, sent.clone(), IfTaken::Replace);
        let done = act(&home, import).unwrap();
        assert_eq!(done.item, Some(named(long)));
        assert_eq!(&fs::read(shelf.join(long)).unwrap(), content);
        assert_eq!(fs::read(&former).unwrap(), kept, "заменён не тот");
    }
    // Файлу с коротким именем рядом с прежним места нет: подпись у них была бы одна. Мешающего называют по имени, и ничто не тронуто.
    let short = folder.file("sent").join("A.fcreatortemplate");
    fs::write(&short, &first).unwrap();
    fs::remove_file(shelf.join(long)).unwrap();
    home.look_now();
    let refused = act(&home, import(ShelfName::Templates, short, IfTaken::Replace));
    let taken = Err(NotDone::Taken(named("A.fcuttemplate")));
    assert_eq!(refused, taken);
    // И названный прямо: рядом с ним похожего имени молча не заводят.
    let put = act(&home, template("A.fcuttemplate", "four", IfTaken::Refuse));
    assert_eq!(put, taken);
    assert_eq!(fs::read(&former).unwrap(), kept);
    assert_eq!(templates(&home), ["A.fcuttemplate"]);
}

/// Человек заменяет шаблон, который только что убрало облако. Рядом лежит похожий, но просили не о нём: он цел, а просящему отказ.
#[test]
fn a_new_edition_never_falls_on_a_look_alike() {
    // Второе имя с пробелом впереди: без него это уже другой файл.
    for (chosen, look_alike) in [
        ("A.fcuttemplate", "A.fcuttemplate.fcreatortemplate"),
        (" Plate.fcreatortemplate", "Plate.fcreatortemplate"),
    ] {
        let folder = TempDir::new("shelves-gone-edition");
        let home = ShelvesHome::in_folder(folder.path());
        let shelf = folder.file("data/templates");
        for (name, file) in [("First", chosen), ("Second", look_alike)] {
            act(&home, template(name, name, IfTaken::Refuse)).unwrap();
            fs::rename(
                shelf.join(format!("{name}.fcreatortemplate")),
                shelf.join(file),
            )
            .unwrap();
        }
        home.look_now();
        let name = crate::template_shelf::place_of(Path::new(chosen));
        let kept = fs::read(shelf.join(look_alike)).unwrap();
        // Пока оба на месте, заменяют названный.
        act(&home, template(&name, "new", IfTaken::Replace)).unwrap();
        assert_eq!(fs::read(shelf.join(look_alike)).unwrap(), kept, "{chosen}");
        home.look_now();
        let version = home.seen().version;
        fs::remove_file(shelf.join(chosen)).unwrap();
        for expected in [Some(version), None] {
            let deed = template(&name, "newer", IfTaken::Replace);
            let refused = act(&home, Order { deed, expected });
            let is_refused = match expected {
                Some(_) => {
                    matches!(&refused, Err(NotDone::MovedOn { item, .. }) if item.name == name)
                }
                None => matches!(&refused, Err(NotDone::Taken(item)) if item.name != name),
            };
            assert!(is_refused, "{chosen}: {refused:?}");
            assert_eq!(fs::read(shelf.join(look_alike)).unwrap(), kept, "{chosen}");
        }
    }
}

/// Прежний черновик остался вторым именем файла, который уже отдали. Новая копия в него не пишет: отданное не меняется.
#[test]
fn a_copy_never_writes_into_a_file_that_is_there() {
    let folder = TempDir::new("shelves-left-draft");
    let home = ShelvesHome::in_folder(folder.path());
    let own = folder.file("data/effects");
    let out = folder.file("out");
    fs::create_dir_all(&own).unwrap();
    fs::create_dir(&out).unwrap();
    fs::write(own.join("Warm.cube"), CUBE).unwrap();
    home.look_now();
    let export = || Deed::Export {
        what: Exported::Item {
            shelf: ShelfName::Luts,
            item: named("Warm.cube"),
        },
        into: out.clone(),
    };
    act(&home, export()).unwrap();
    let given = out.join("Warm.cube");
    let left = format!(".Warm.cube.{}.part", std::process::id());
    fs::hard_link(&given, out.join(left)).unwrap();
    fs::write(own.join("Warm.cube"), format!("# new\n{CUBE}")).unwrap();
    let done = act(&home, export()).unwrap();
    assert_eq!(done.also, Also::Place(out.join("Warm 2.cube")));
    assert_eq!(text_of(&given), CUBE, "отданный файл переписан");
    assert_eq!(text_of(&out.join("Warm 2.cube")), format!("# new\n{CUBE}"));
}

/// Полку, которую мы сами только что записали, стёрли: это такая же чужая перемена, как любая другая.
#[test]
fn a_file_removed_right_after_our_write_is_noticed() {
    let folder = TempDir::new("shelves-removed-file");
    let home = ShelvesHome::in_folder(folder.path());
    act(&home, curve("Mine", Easing::Hold, IfTaken::Refuse)).unwrap();
    fs::remove_file(curve_file(&folder)).unwrap();
    home.look_now();
    assert_eq!(curves(&home), []);
}
