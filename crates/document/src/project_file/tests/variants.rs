//! Рабочие ветки в файле: каждая возвращается со своим началом, проект без веток прежний, а счёт номеров у всех один.
use crate::{
    editor::tests::{
        choosing::random_work,
        dice::{Dice, rich_document, runs},
        merging::random_base,
    },
    model::{project::Project, time::Time},
    project_file::{
        AtomicProjectWriter, InFile, LoadError, MOST_VARIANTS, ProjectRecord, SavedVariant,
        Variants, WriteError, decode, encode, load_document, raise_counter, save_document,
        schema::FORMAT_VERSION,
    },
    test_support::TempDir,
};
use serde_json::{Value, json};

fn variant(id: u64, parent: u64, [base, document]: [&Project; 2]) -> SavedVariant {
    SavedVariant {
        id,
        name: format!("Try {id}"),
        parent,
        made_by: id.is_multiple_of(2).then(|| "claude".to_owned()),
        base: base.clone(),
        document: document.clone(),
    }
}

/// Дорога через настоящий файл.
fn reopened(main: &Project, variants: &Variants) -> Result<(Project, Variants), LoadError> {
    let folder = TempDir::new("variants");
    let path = folder.path().join("project.fcreator");
    let record = ProjectRecord::from(main).with_variants(variants);
    save_document(record, &path, &AtomicProjectWriter::new()).unwrap();
    let loaded = load_document(&path)?;
    Ok((loaded.document, loaded.variants))
}

/// Главная ушла вперёд, ветка правлена, у ветки своя ветка: всё возвращается равным, со своим началом каждая.
#[test]
fn every_variant_comes_back_with_its_base() {
    for run in runs() {
        let mut dice = Dice::new(run + 700_000);
        let start = random_base(&mut dice);
        let (one, _) = random_work(&mut dice, &start, 5);
        let (two, _) = random_work(&mut dice, &one, 3);
        let (main, _) = random_work(&mut dice, &start, 4);
        let variants = Variants {
            shown: 4,
            next: 9,
            list: vec![variant(2, 1, [&start, &one]), variant(4, 2, [&one, &two])],
        };
        let (document, read) = reopened(&main, &variants).unwrap();
        assert_eq!(document, main, "прогон {run}");
        assert_eq!(read, variants, "прогон {run}");
        // Номер, взятый в одной ветке, в другой уже не выдадут.
        let free = document.free_number();
        assert!(
            read.list
                .iter()
                .all(|one| one.document.free_number() == free)
        );
        assert!(free >= main.free_number());
    }
}

/// Проект без веток не прибавил ни байта, а ветка весит столько, сколько в ней сделано.
#[test]
fn a_project_without_variants_weighs_the_same() {
    let project = rich_document();
    let plain = encode(&project).unwrap();
    let none = Variants::default();
    let same = encode(ProjectRecord::from(&project).with_variants(&none)).unwrap();
    assert_eq!(plain, same);
    let mut one = project.clone();
    one.add_marker(Time::from_ticks(35_280_000 * 90)).unwrap();
    let variants = Variants {
        list: vec![variant(2, 1, [&project, &one])],
        next: 3,
        ..Variants::default()
    };
    let with = encode(ProjectRecord::from(&project).with_variants(&variants)).unwrap();
    assert!(
        with.len() < plain.len() + 1500,
        "{}",
        with.len() - plain.len()
    );
}

/// Файл прежней версии открывается одной главной веткой.
#[test]
fn a_former_file_has_only_the_main_variant() {
    let project = rich_document();
    let mut file: Value = serde_json::from_slice(&encode(&project).unwrap()).unwrap();
    assert_eq!(file["version"], json!(FORMAT_VERSION));
    file["version"] = json!(52);
    let folder = TempDir::new("former");
    let path = folder.path().join("former.fcreator");
    std::fs::write(&path, serde_json::to_vec(&file).unwrap()).unwrap();
    let loaded = load_document(&path).unwrap();
    assert_eq!(loaded.document, project);
    assert_eq!(loaded.variants, Variants::default());
    assert_eq!(encode(&loaded.document).unwrap(), encode(&project).unwrap());
}

/// Счёт номеров дописывают в готовый файл, и ветки при этом остаются.
#[test]
fn raising_the_counter_keeps_the_variants() {
    let project = rich_document();
    let mut one = project.clone();
    one.add_marker(Time::from_ticks(35_280_000 * 90)).unwrap();
    let variants = Variants {
        shown: 2,
        next: 3,
        list: vec![variant(2, 1, [&project, &one])],
    };
    let folder = TempDir::new("counter");
    let path = folder.path().join("project.fcreator");
    let writer = AtomicProjectWriter::new();
    let record = ProjectRecord::from(&project).with_variants(&variants);
    let saved = save_document(record, &path, &writer).unwrap();
    let reached = project.free_number() + 40;
    let known = InFile {
        document: &project,
        print: saved.print,
    };
    raise_counter(&path, (known, reached), &writer).unwrap();
    let loaded = load_document(&path).unwrap();
    assert_eq!(loaded.variants, variants);
    assert_eq!(loaded.document.free_number(), reached);
}

/// Ветки в файле стоят как попало: выросшая бывает раньше родителя. Открывается такой файл так же, а записанный заново — ещё раз.
#[test]
fn the_order_of_variants_means_nothing() {
    let project = rich_document();
    let mut one = project.clone();
    one.add_marker(Time::from_ticks(35_280_000 * 90)).unwrap();
    let parents = [(4, 2), (2, 3), (3, 1)];
    let list = parents.map(|(id, parent)| variant(id, parent, [&project, &one]));
    let variants = Variants {
        shown: 2,
        next: 5,
        list: list.to_vec(),
    };
    let (document, read) = reopened(&project, &variants).unwrap();
    let told: Vec<_> = read.list.iter().map(|own| (own.id, own.parent)).collect();
    assert_eq!(told, [(2, 3), (3, 1), (4, 2)]);
    assert_eq!(read.shown, 2);
    assert_eq!(reopened(&document, &read).unwrap(), (document, read));
}

/// Круг, двойник, чужой номер и счёт у края — отказ до того, как прочитан хоть один документ.
#[test]
fn variants_that_do_not_add_up_are_refused() {
    let project = rich_document();
    let refused = |parents: &[(u64, u64)], next: u64| {
        let own = [&project, &project];
        let list = parents.iter();
        let variants = Variants {
            shown: 1,
            next,
            list: list
                .map(|(id, parent)| variant(*id, *parent, own))
                .collect(),
        };
        reopened(&project, &variants).unwrap_err()
    };
    let broken = |id: u64| LoadError::BrokenVariant {
        name: format!("Try {id}"),
    };
    assert_eq!(refused(&[(2, 2)], 9), broken(2));
    assert_eq!(refused(&[(5, 1), (2, 3), (3, 4), (4, 2)], 9), broken(2));
    assert_eq!(refused(&[(2, 1), (2, 1)], 9), broken(2));
    assert_eq!(refused(&[(2, 1), (3, 8)], 9), broken(3));
    assert_eq!(refused(&[(0, 1)], 9), broken(0));
    assert_eq!(refused(&[(9, 1)], 9), broken(9));
    let ended = LoadError::VariantNumbersEnded { next: u64::MAX };
    assert_eq!(refused(&[(2, 1)], u64::MAX), ended);
    assert_eq!(refused(&[], u64::MAX), ended);
}

/// Веток больше предела — отказ с обоими числами: молча открыть часть — потерять остальное. А до предела номера сверяют один
/// раз, сколько бы веток ни было.
#[test]
fn too_many_variants_are_refused_with_the_number() {
    let project = Project::new(Default::default());
    let many = |count: u64| {
        let list = (2..count + 2).map(|id| {
            // Длинная цепочка: каждая выросла из прошлой.
            variant(id, id - 1, [&project, &project])
        });
        Variants {
            shown: 1,
            next: count + 2,
            list: list.collect(),
        }
    };
    let whole = many(MOST_VARIANTS as u64);
    let (_, read) = reopened(&project, &whole).unwrap();
    assert_eq!(read.list.len(), MOST_VARIANTS);
    let (found, most) = (MOST_VARIANTS + 1, MOST_VARIANTS);
    let record = |variants| encode(ProjectRecord::from(&project).with_variants(variants));
    // Записать больше нельзя: такой файл сама же программа не открыла бы.
    let odd = many(found as u64);
    let refused = record(&odd).unwrap_err();
    assert_eq!(refused, WriteError::TooManyVariants { found, most });
    // А чужой файл бывает и таким.
    let mut file: Value = serde_json::from_slice(&record(&whole).unwrap()).unwrap();
    let list = file["variants"]["list"].as_array_mut().unwrap();
    let mut one_more = list[0].clone();
    one_more["id"] = json!(found + 1);
    list.push(one_more);
    let folder = TempDir::new("many");
    let path = folder.path().join("many.fcreator");
    std::fs::write(&path, serde_json::to_vec(&file).unwrap()).unwrap();
    let refused = load_document(&path).unwrap_err();
    assert_eq!(refused, LoadError::TooManyVariants { found, most });
}

/// Испорченная ветка — отказ с её именем, а не молча пропавшая работа. Документу шаблона ветки не мешают.
#[test]
fn a_broken_variant_is_refused_by_name() {
    let project = rich_document();
    let mut one = project.clone();
    one.add_marker(Time::from_ticks(35_280_000 * 90)).unwrap();
    let variants = Variants {
        list: vec![variant(2, 1, [&project, &one])],
        next: 3,
        ..Variants::default()
    };
    let record = ProjectRecord::from(&project).with_variants(&variants);
    let good: Value = serde_json::from_slice(&encode(record).unwrap()).unwrap();
    type Spoil = fn(&mut Value);
    let spoils: [Spoil; 5] = [
        |file| file["variants"]["list"][0]["parent"] = json!(7),
        |file| file["variants"]["list"][0]["id"] = json!(1),
        |file| file["variants"]["next"] = json!(2),
        |file| file["variants"]["list"][0]["changes"][0]["at"] = json!(["markers", 999_999, "at"]),
        |file| {
            let changes = &mut file["variants"]["list"][0]["changes"];
            *changes = json!([{ "at": ["settings", "frame_size", "width"], "put": 0 }]);
        },
    ];
    let folder = TempDir::new("broken");
    let path = folder.path().join("broken.fcreator");
    for (at, spoil) in spoils.into_iter().enumerate() {
        let mut file = good.clone();
        spoil(&mut file);
        let bytes = serde_json::to_vec(&file).unwrap();
        std::fs::write(&path, &bytes).unwrap();
        let refused = load_document(&path).unwrap_err();
        let name = "Try 2".to_owned();
        assert_eq!(refused, LoadError::BrokenVariant { name }, "{at}");
        assert_eq!(decode(&bytes).as_ref(), Ok(&project), "{at}");
    }
}
