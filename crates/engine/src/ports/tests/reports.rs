//! Отчёт чужой программой: состав, запись в разрешённую папку и то, чего она в него не положит.
use super::*;
use crate::black_box::{BlackBox, checking::check_report};
use recorder::Settings as RecorderSettings;
use trace::Recorder;

const CONTENTS: &str = "diagnostics.contents";
const SAVE: &str = "diagnostics.save_report";
const TO_SAVE: [Right; 3] = [Right::ReadProject, Right::ReadDeep, Right::WriteFiles];

fn ready() -> (Bench, BlackBox, Value) {
    let folder = TempDir::new("report-ports");
    let film = folder.path().join("film.mov");
    std::fs::write(&film, vec![7_u8; 1000]).unwrap();
    let video = MediaStreams::only(MediaKind::Video);
    let bench = Bench::with(film_of(&film, video, 3.0), None, folder, settings());
    let mut settings = RecorderSettings::default();
    settings.triggers.after = Duration::ZERO;
    // Даже если человек разрешил отдавать имена и тексты, программе их не дают: разрешал он себе.
    settings.package.share = recorder::Sensitivity::ALL.iter().copied().collect();
    let journal = Recorder::new(settings.rings()).unwrap();
    let black_box = BlackBox::on(journal, settings);
    black_box.watch_project(&bench.host);
    bench.diagnostics.follow(&black_box);
    let incident = black_box.keep_last(Duration::from_secs(1));
    (bench, black_box, incident.unwrap().0.into())
}

#[test]
fn a_program_saves_a_report_without_anything_personal() {
    let (bench, _black_box, incident) = ready();
    let program = bench.program("doctor", &TO_SAVE);
    let input = json!({ "incident": incident });
    let contents = program.read(CONTENTS, input, None).unwrap().items;
    let pieces = contents["pieces"].as_array().unwrap();
    let state = |kind: &str| {
        let own = pieces.iter().find(|own| own["kind"] == kind);
        own.unwrap()["is_included"].clone()
    };
    assert_eq!(
        (state("outline"), state("document")),
        (true.into(), false.into())
    );
    // Отпечаток исходника программа видит в списке закрытым, а в самом отчёте его нет, хотя человек себе его разрешил.
    let prints = pieces
        .iter()
        .find(|own| own["sensitivity"] == json!(["fingerprints"]));
    assert_eq!(prints.unwrap()["is_included"], false);
    let limits = contents["limits"].as_array().unwrap();
    assert!(limits.iter().all(|own| own["words"].is_string()));

    let path = bench.folder.path().join("report");
    let input = json!({ "incident": incident, "path": path });
    let saved = program.act("save", SAVE, input.clone()).unwrap();
    assert!(saved["bytes"].as_u64().unwrap() > 0);
    let checked = check_report(&path).unwrap();
    assert!(checked.is_good());
    assert_eq!(saved["files"], checked.files.len());
    let files = std::fs::read_dir(&path).unwrap().flatten();
    let read = files.map(|file| std::fs::read(file.path()).unwrap());
    let whole: Vec<u8> = read.flatten().collect();
    let whole = String::from_utf8_lossy(&whole);
    assert!(whole.contains("\"extension\"") && !whole.contains("sha256_of_ends"));
    // Повтор той же просьбы отвечает прежним, а новая просьба прежнего отчёта не затирает.
    assert_eq!(program.act("save", SAVE, input.clone()).unwrap(), saved);
    let refused = program.act("again", SAVE, input).unwrap_err();
    assert_eq!(reason(&refused), reasons::FILE_EXISTS);
}

#[test]
fn a_report_needs_both_rights_and_its_own_folder() {
    let (bench, _black_box, incident) = ready();
    let path = bench.folder.path().join("report");
    let input = json!({ "incident": incident, "path": path });
    let reader = bench.program("reader", &[Right::ReadProject, Right::ReadDeep]);
    let refused = reader.act("save", SAVE, input.clone()).unwrap_err();
    assert_eq!(refused.code, RefusalCode::Forbidden);
    let writer = bench.program("writer", &[Right::ReadProject, Right::WriteFiles]);
    let refused = writer.act("save", SAVE, input).unwrap_err();
    assert_eq!(refused.code, RefusalCode::Forbidden);
    let both = bench.program("both", &TO_SAVE);
    let outside = json!({ "incident": incident, "path": "/tmp/elsewhere-report" });
    let refused = both.act("outside", SAVE, outside).unwrap_err();
    assert_eq!(refused.code, RefusalCode::Forbidden);
    let gone = json!({ "incident": 99, "path": path });
    let refused = both.act("gone", SAVE, gone).unwrap_err();
    assert_eq!(reason(&refused), reasons::INCIDENT_GONE);
    assert!(!path.exists());
}
