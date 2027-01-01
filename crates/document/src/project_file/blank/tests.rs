//! Белый список: чего в нём нет, того нет и в строении, а новое поле записи напоминает о себе здесь.
#![allow(clippy::unwrap_used)]
use super::*;
use crate::project_file::{
    masks::{FixActionFile, FixStrokeFile, MaskObjectFile, ObjectEdgeFile, ObjectFixFile},
    music::{AnchorFile, NoteFile},
    numbers::Number,
};
use serde::Serialize;
use serde_json::json;
use std::{collections::BTreeSet, fs, path::Path};

fn blanked(value: &impl Serialize) -> Value {
    value
        .serialize(Blanking::of(&RefCell::default(), ""))
        .unwrap()
}

/// Запись проекта завтрашнего дня: у знакомых появились поля, о которых строение ещё не решило, и одно из них — целая новая запись.
#[test]
fn a_new_field_does_not_pass_until_it_is_allowed() {
    #[derive(Serialize)]
    struct MarkerFile {
        id: u64,
        at_ticks: i64,
        name: &'static str,
        /// Новое поле: число выдало бы не меньше слова.
        telephone: u64,
        reminder: ReminderFile,
    }
    #[derive(Serialize)]
    struct ReminderFile {
        text: &'static str,
    }
    #[derive(Serialize)]
    struct ClipFile {
        id: u64,
        content: Content,
        rating: f32,
        motions: Vec<Motion>,
        keyframes: Unheard,
    }
    /// Вложенные прямо в клип записи имени не называют, но и из них новое не проходит.
    #[derive(Serialize)]
    struct Content {
        kind: &'static str,
        #[serde(flatten)]
        inside: Inside,
    }
    #[derive(Serialize)]
    struct Inside {
        folded: bool,
        diary: &'static str,
    }
    #[derive(Serialize)]
    struct Motion {
        #[serde(flatten)]
        inside: Inside,
        strength: f32,
    }
    #[derive(Serialize)]
    struct Unheard {
        #[serde(flatten)]
        inside: Inside,
    }
    let marker = MarkerFile {
        id: 7,
        at_ticks: 30,
        name: "Zebra",
        telephone: 380_441_234_567,
        reminder: ReminderFile { text: "Zebra" },
    };
    assert_eq!(
        blanked(&marker),
        json!({ "id": 7, "at_ticks": 30, "name": "xxxxx" })
    );
    let inside = || Inside {
        folded: true,
        diary: "Zebra",
    };
    let clip = ClipFile {
        id: 7,
        content: Content {
            kind: "group",
            inside: inside(),
        },
        rating: 0.5,
        motions: vec![Motion {
            inside: inside(),
            strength: 0.5,
        }],
        keyframes: Unheard { inside: inside() },
    };
    let expected = json!({
        "id": 7,
        "content": { "kind": "group", "folded": true },
        "motions": [{ "strength": 0.5 }],
        // Вложенной записи здесь не ждали: из неё не прошло ничего.
        "keyframes": {},
    });
    assert_eq!(blanked(&clip), expected);
}

/// Поля, которых в строении нет нарочно. Новому полю проекта место либо здесь, либо в белом списке.
const LEFT_OUT: &[(&str, &[&str])] = &[
    // Личность проекта, вид окна, соседние ветки и место прежнего файла к одному монтажу не относятся.
    (
        "FileEnvelope",
        &[
            "identity",
            "view",
            "marks",
            "copy",
            "variants",
            "physics_left_at",
        ],
    ),
    // По ним узнают, до какого места дошла работа человека, и ничего о самом монтаже.
    ("MarkFile", &["opening", "work", "choices"]),
    // Где лежит копия и где проект жил: пути человека.
    ("CopyLabel", &["at", "former"]),
    ("IdentityFile", &["id", "copied_from"]),
    ("ViewFile", &["preview_quality"]),
    // Поправки кистью — это готовый силуэт.
    ("MaskObjectFile", &["fixes"]),
    ("ObjectFixFile", &["at", "side", "shape", "strokes"]),
    ("FixStrokeFile", &["action", "reach", "snap", "points"]),
    // Рисунок из файла: и контуры, и какой деталь прочитали.
    ("PieceFile", &["even_odd", "tracks"]),
    ("TrackFile", &["closed", "knots"]),
    ("OriginFile", &["name", "values", "place"]),
];
/// Записи, которые в файл проекта сами не ложатся: шапка — отдельно от него, прочие — в кусок для буфера обмена и в перемены веток.
const ELSEWHERE: &[&str] = &["FileHeader", "ChangeFile"];
/// Записи, поля которых лежат прямо среди полей другой.
const CARRIED_BY: &[(&str, &str)] = &[
    ("ParticlesFile", "ClipContentFile"),
    ("PerformanceFile", "ClipContentFile"),
    ("MotionKindFile", "MotionFile"),
    ("LeadSourceFile", "LeadFile"),
    ("FormulaFile", "LeadFile"),
    ("KnobFile", "KnobAddressFile"),
];

/// Записи файла проекта и их поля, как они названы в самом коде.
fn fields_of_the_code() -> Vec<(String, String)> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/project_file");
    let mut found = Vec::new();
    for file in fs::read_dir(folder).unwrap() {
        let path = file.unwrap().path();
        let name = path.file_stem().unwrap().to_str().unwrap().to_owned();
        let is_code = path.extension().is_some_and(|own| own == "rs");
        // Кусок для буфера обмена и файл веток в строение не идут.
        if !is_code || ["blank", "fragment", "variants"].contains(&&*name) {
            continue;
        }
        let code = fs::read_to_string(path).unwrap();
        let (mut record, mut is_written, mut is_carried) = (None::<String>, false, false);
        for line in code.lines() {
            let words = line.trim_start();
            if words.starts_with("#[derive(") {
                is_written = words.contains("Serialize");
            }
            let opening = words.strip_prefix("pub ").unwrap_or(words);
            let opening = opening
                .strip_prefix("struct ")
                .or_else(|| opening.strip_prefix("enum "));
            if let Some(opening) = opening
                && line.ends_with('{')
            {
                let name = opening.split([' ', '<']).next().unwrap();
                record = is_written.then(|| name.to_owned());
                is_written = false;
            } else if line == "}" {
                record = None;
            }
            let Some(record) = &record else {
                continue;
            };
            if words.starts_with("//") {
                continue;
            }
            // Вложенное прямо в запись своего имени в файле не имеет.
            if words.contains("flatten") {
                is_carried = true;
                continue;
            }
            // Поля стоят по одному в строке, а у вариантов перечисления — и подряд, внутри скобок.
            let inside = words.split_once('{').map_or(words, |(_, inside)| inside);
            for field in inside.split(", ") {
                let field = field.trim().trim_start_matches("pub ");
                let Some((name, _)) = field.split_once(": ") else {
                    continue;
                };
                let is_name = |one: char| one.is_ascii_lowercase() || one == '_';
                if !name.is_empty() && name.chars().all(|one| is_name(one) || one.is_numeric()) {
                    if !is_carried {
                        found.push((record.clone(), name.to_owned()));
                    }
                    is_carried = false;
                }
            }
        }
    }
    found
}

/// О каждом поле файла проекта решено: проходит оно или нет. Добавили поле и забыли — проверка называет его.
#[test]
fn every_field_of_the_project_file_is_decided_about() {
    let known = fields_of_the_code();
    assert!(known.len() > 400, "код прочитан не весь: {}", known.len());
    let is_left_out = |record: &str, field: &str| {
        let mut own = LEFT_OUT.iter().filter(|(known, _)| *known == record);
        own.any(|(_, fields)| fields.contains(&field))
    };
    let mut undecided = BTreeSet::new();
    for (record, field) in &known {
        // В файле поле зовётся иначе, чем в коде.
        let field = if field == "noise_removal" {
            "denoise"
        } else {
            field
        };
        let carrier = CARRIED_BY.iter().find(|(own, _)| own == record);
        let record = carrier.map_or(&**record, |(_, carrier)| carrier);
        let is_shown = fields::shown(record, field).is_some();
        if ELSEWHERE.contains(&record) {
            continue;
        }
        if is_shown == is_left_out(record, field) {
            undecided.insert(format!("{record}.{field}"));
        }
    }
    assert_eq!(undecided, BTreeSet::new());
}

/// Силуэт, показанный рукой, и мелодия: от них остаётся только счёт.
#[test]
fn drawn_by_hand_and_played_is_not_there() {
    let fix = ObjectFixFile {
        at: 3,
        side: 4,
        shape: "AQID".to_owned(),
        strokes: vec![FixStrokeFile {
            action: FixActionFile::Add,
            reach: Some(0.1),
            snap: 0.0,
            points: vec![[0.31, 0.32]],
        }],
    };
    let object = MaskObjectFile {
        shown_at: 3,
        frame: Some([0.11, 0.12, 0.13, 0.14]),
        points: vec![[0.21, 0.22], [0.23, 0.24]],
        extra: vec![[0.26, 0.27]],
        reading: Some(1),
        edge: ObjectEdgeFile::Hair,
        fixes: vec![fix],
        made_from: Some("12-0123456789abcdef0123456789abcdef".to_owned()),
    };
    let shown = blanked(&object);
    // По примете узнали бы, какой это файл.
    assert!(!shown.to_string().contains("0123456789abcdef"));
    assert_eq!(shown["shown_at"], 3);
    assert_eq!(shown.get("fixes"), None);
    assert_eq!(shown["points"].as_array().unwrap().len(), 2);
    let text = shown.to_string();
    // Четверть — это условное место, а не прежнее.
    for number in (11..=32).filter(|number| *number != 25) {
        assert!(!text.contains(&format!("0.{number}")), "0.{number}: {text}");
    }

    let note = |pitch| NoteFile {
        id: Number::from(5),
        from: AnchorFile::Beat(0),
        to: AnchorFile::Beat(1),
        pitch,
        strength: 0.8,
        expression: Default::default(),
    };
    let (low, high) = (blanked(&note(43.0)), blanked(&note(71.5)));
    assert_eq!(low, high);
    assert_eq!(low["from"], json!({ "beat": 0 }));
}
