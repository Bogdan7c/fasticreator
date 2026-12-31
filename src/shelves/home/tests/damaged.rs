//! Испорченные файлы полок любой формы: файл остаётся как есть, просящий получает отказ, а поток, который исполняет просьбы, жив.
use super::*;
use crate::shelves::records::Layout;
use effect_catalog::KnobValues;
use property::Id;
use serde_json::{Value, json};

/// Просьба положить на эту полку что-нибудь годное.
fn good(layout: Layout) -> Deed {
    let (item, content) = match layout.shelf() {
        ShelfName::EffectPresets => {
            let radius = Id::new("radius").unwrap();
            let values: KnobValues = [(radius, 5.0_f32.into())].into_iter().collect();
            let item = ShelfItem {
                effect: Some("gaussian_blur".to_owned()),
                name: "New".to_owned(),
            };
            (item, Content::Preset(values))
        }
        ShelfName::Curves => (named("New"), Content::Curve(Easing::Hold)),
        _ => {
            let style = Content::Style {
                style: Default::default(),
                motions: Vec::new(),
            };
            (named("New"), style)
        }
    };
    Deed::Put {
        item,
        content: Box::new(content),
        if_taken: IfTaken::Refuse,
    }
}

/// Всё, что может оказаться на месте файла полки с полем `field`.
fn broken(field: &str, is_by_effect: bool) -> Vec<String> {
    let list = |records: Value| match is_by_effect {
        true => json!({ field: { "gaussian_blur": records } }).to_string(),
        false => json!({ field: records }).to_string(),
    };
    let nothing = if is_by_effect { "{}" } else { "[]" };
    vec![
        String::new(),
        "[]".to_owned(),
        "[[]]".to_owned(),
        "[{}]".to_owned(),
        format!("[{nothing}]"),
        "null".to_owned(),
        "7".to_owned(),
        "\"text\"".to_owned(),
        "true".to_owned(),
        "{}".to_owned(),
        json!({ field: null }).to_string(),
        json!({ field: 7 }).to_string(),
        json!({ field: "text" }).to_string(),
        // Список вместо словаря и словарь вместо списка.
        json!({ field: if is_by_effect { json!([]) } else { json!({}) } }).to_string(),
        json!({ field: { "gaussian_blur": 7 } }).to_string(),
        list(json!([7])),
        list(json!([null])),
        list(json!([[]])),
        // Запись списком полей: разбор структур такое принимает, а полем её не назвать.
        list(json!([["Listed", "hold"]])),
        list(json!([["Listed", {}]])),
        list(json!([{}])),
        list(json!([{ "name": 7 }])),
        list(json!([{ "name": null }])),
        // Обрыв посередине.
        list(json!([{ "name": "Cut" }]))[..20].to_owned(),
        format!("{} хвост", json!({ field: {} })),
        // Два ключа с одним именем: одного из списков программа не увидела бы и стёрла.
        format!("{{\"{field}\": {nothing}, \"{field}\": {nothing}}}"),
        format!("{{\"{field}\": {nothing}, \"mine\": 1, \"mine\": 2}}"),
        "[".repeat(100_000),
    ]
}

#[test]
fn no_shape_of_a_broken_file_is_touched_or_stops_the_owner() {
    for layout in Layout::ALL {
        let is_by_effect = layout.shelf() == ShelfName::EffectPresets;
        let field = match layout.shelf() {
            ShelfName::EffectPresets => "effects",
            ShelfName::Curves => "curves",
            _ => "styles",
        };
        for text in broken(field, is_by_effect) {
            let folder = TempDir::new("shelves-broken");
            let file = curve_file(&folder).with_file_name(layout.file());
            fs::write(&file, &text).unwrap();
            let home = ShelvesHome::in_folder(folder.path());
            home.look_now();
            let shown: String = text.chars().take(60).collect();
            let ticket = home.ask_as_owner(Cause::kernel(), good(layout));
            assert!(home.do_asked());
            let (answered, answer) = home.take_answer().unwrap();
            assert_eq!(answered, ticket);
            assert!(
                matches!(answer, Err(NotDone::Damaged { .. })),
                "{field}: {shown}: {answer:?}"
            );
            assert_eq!(text_of(&file), text, "{field}: файл тронут: {shown}");
            assert!(home.seen().troubles.contains_key(&layout.shelf()));
            // Соседней полке это не мешает.
            let next = Layout::ALL.into_iter().find(|own| *own != layout).unwrap();
            assert!(act(&home, good(next)).is_ok());
        }
    }
}

/// Файл, который не помещается в память, и то, что файлом не является, не читают вовсе.
#[test]
fn a_huge_file_is_not_read() {
    for layout in Layout::ALL {
        let folder = TempDir::new("shelves-huge");
        let file = curve_file(&folder).with_file_name(layout.file());
        // Места на диске он не занимает, а размер у него настоящий.
        fs::File::create(&file).unwrap().set_len(1 << 40).unwrap();
        let home = ShelvesHome::in_folder(folder.path());
        home.look_now();
        let refused = act(&home, good(layout));
        assert!(
            matches!(&refused, Err(NotDone::NotRead { why, .. }) if why.contains("large")),
            "{refused:?}"
        );
        assert_eq!(fs::metadata(&file).unwrap().len(), 1 << 40);
        // Огромный шрифт в папке полки: обход идёт сам, и просьбы для этого не нужно.
        let fonts = folder.file("data/fonts");
        fs::create_dir_all(&fonts).unwrap();
        let font = fs::File::create(fonts.join("film.ttf")).unwrap();
        font.set_len(1 << 40).unwrap();
        home.look_now();
        let fonts = home.seen().contents.fonts;
        // Он на полке виден, только семейств в нём не нашли.
        let film = fonts.iter().find(|own| own.file == "film.ttf");
        assert!(
            film.is_some_and(|film| film.families.is_empty()),
            "{fonts:?}"
        );
    }
}

/// Файл вырос почти до предела. Запись, после которой мы сами его уже не прочли бы, не делают: полка осталась бы без единой вещи.
#[test]
fn a_file_never_grows_past_what_can_be_read() {
    let folder = TempDir::new("shelves-full");
    let file = curve_file(&folder);
    let mut text = json!({ "curves": [], "notes": "" });
    let edge = usize::try_from(crate::personal_file::LARGEST_FILE).unwrap();
    // Отступы при записи добавляют своё; новой записи места уже не хватит.
    let own = serde_json::to_string_pretty(&text).unwrap().len();
    text["notes"] = "x".repeat(edge - own).into();
    let text = serde_json::to_string_pretty(&text).unwrap();
    assert_eq!(text.len(), edge);
    fs::write(&file, &text).unwrap();
    let home = ShelvesHome::in_folder(folder.path());
    assert!(curves(&home).is_empty() && home.seen().troubles.is_empty());
    let refused = act(&home, curve("Last", Easing::Hold, IfTaken::Refuse));
    assert!(
        matches!(&refused, Err(NotDone::NotWritten { why, .. }) if why.contains("large")),
        "{refused:?}"
    );
    assert!(text_of(&file) == text, "файл тронут");
    assert!(curves(&home).is_empty());
}

/// Одно имя написали дважды рукой: видна и правится первая запись, а вторая не пропадает и показывается, когда первой не стало.
#[test]
fn a_second_record_of_one_name_is_never_lost() {
    let folder = TempDir::new("shelves-twice");
    let file = curve_file(&folder);
    let twice = json!({ "curves": [
        { "name": "Snappy", "easing": "hold", "author": "me" },
        { "name": "Even" },
        { "name": "Snappy", "easing": { "spring": { "bounce": 0.5, "part": [0.0, 1.0] } }, "author": "cloud" },
    ] });
    fs::write(&file, twice.to_string()).unwrap();
    let home = ShelvesHome::in_folder(folder.path());
    let names = |home: &ShelvesHome| -> Vec<String> {
        curves(home).into_iter().map(|(name, _)| name).collect()
    };
    assert_eq!(names(&home), ["Snappy", "Even"], "показана первая");
    assert_eq!(curves(&home)[0].1, Easing::Hold);

    act(&home, curve("Snappy", spring(0.1), IfTaken::Replace)).unwrap();
    let written: Value = serde_json::from_str(&text_of(&file)).unwrap();
    assert_eq!(written["curves"].as_array().unwrap().len(), 3);
    assert_eq!(written["curves"][2]["author"], "cloud");
    // Поля, которых эта программа не знает, у заменённой записи уходят вместе с ней.
    assert!(written["curves"][0].get("author").is_none());

    act(&home, remove(ShelfName::Curves, "Snappy")).unwrap();
    assert_eq!(names(&home), ["Even", "Snappy"], "вторая теперь видна");
    assert_eq!(curves(&home)[1].1, spring(0.5));
    let again = ShelvesHome::in_folder(folder.path());
    assert_eq!(names(&again), ["Even", "Snappy"]);
    act(&home, remove(ShelfName::Curves, "Snappy")).unwrap();
    assert_eq!(names(&home), ["Even"]);
}
