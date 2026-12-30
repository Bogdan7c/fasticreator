//! Отчёт в живом окне: человек видит состав, решает, что отдать, и получает ровно выбранное.
use super::*;
use crate::black_box::checking::check_report;
use egui::accesskit::Toggled;
use egui_kittest::kittest::NodeT as _;
use recorder::PieceKind;

fn bench(target: &Path) -> Bench {
    let mut bench = Bench::new(quick(|_| {}));
    let app = bench.window.app();
    let host = app.controller.host().clone();
    app.black_box.watch_project(&host);
    let facts = crate::workspace::facts_for_report(app.workspace.settings());
    app.black_box.describe_settings(facts);
    let picker = ReportPicker(target.to_owned());
    app.attach_save_flow(Box::new(AtomicProjectWriter::new()), Box::new(picker));
    bench.open_page();
    bench
}

pub(super) fn everything(package: &Path) -> String {
    let files = std::fs::read_dir(package).unwrap().flatten();
    let read = files.map(|file| std::fs::read(file.path()).unwrap());
    read.map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .collect()
}

/// Состав длиннее окна: до ручки сначала прокручивают.
fn tick(window: &mut Window, label: &str) {
    let piece = window.harness.get_by_role_and_label(Role::CheckBox, label);
    piece.scroll_to_me();
    window.settle();
    flip(window, label);
}

pub(super) fn save(bench: &mut Bench) {
    bench.window.app().state.last_notice = None;
    press(&mut bench.window, "Choose where to save…");
    bench.wait("отчёт записан", |window| {
        let notice = window.app().state.last_notice.clone();
        notice.is_some_and(|notice| notice.starts_with("Report saved to"))
    });
}

#[test]
fn the_person_sees_the_contents_and_ticks_the_personal_himself() {
    const PROJECT: &str = "Your project as it was at that moment";
    let home = TempDir::new("black-box-choice");
    let mut bench = bench(&home.path().join("plain"));
    let name = {
        let document = bench.window.app().controller.document();
        document
            .media_sources()
            .iter()
            .next()
            .unwrap()
            .name()
            .to_owned()
    };
    bench.window.click("Keep the last minute");
    bench.wait_for_words("You kept this moment");
    bench.window.click("Save report…");
    bench.wait_for_words("What goes into the report");
    // Личное названо личным и стоит отдельно, без галочки.
    for words in [
        "Shows something of your work or files",
        "names and texts of the project",
        "What it cannot tell",
        "Not in this report",
    ] {
        assert!(shows(&mut bench.window, words), "нет «{words}»");
    }
    let is_ticked = |bench: &Bench, label: &str| {
        let harness = &bench.window.harness;
        let piece = harness.get_by_role_and_label(Role::CheckBox, label);
        piece.accesskit_node().toggled() == Some(Toggled::True)
    };
    assert!(!is_ticked(&bench, PROJECT), "личное отмечено само");
    assert!(is_ticked(&bench, "What the editor recorded"));
    save(&mut bench);
    let plain = home.path().join("plain");
    assert!(!everything(&plain).contains(&name));

    let whole = home.path().join("whole");
    let picker = ReportPicker(whole.clone());
    let writer = Box::new(AtomicProjectWriter::new());
    bench
        .window
        .app()
        .attach_save_flow(writer, Box::new(picker));
    bench.window.click("Save report…");
    bench.wait_for_words("What goes into the report");
    tick(&mut bench.window, PROJECT);
    assert!(is_ticked(&bench, PROJECT));
    save(&mut bench);
    let checked = check_report(&whole).unwrap();
    assert!(checked.is_good());
    assert!(
        checked
            .files
            .iter()
            .any(|file| file.kind == PieceKind::Document)
    );
    assert!(everything(&whole).contains(&name));
}

/// Снятая галочка убирает и техническое, а выключенное по ошибке вернуть можно до самой записи.
#[test]
fn an_unticked_piece_stays_at_home() {
    let home = TempDir::new("black-box-unticked");
    let target = home.path().join("report");
    let mut bench = bench(&target);
    bench.window.click("Keep the last minute");
    bench.wait_for_words("You kept this moment");
    bench.window.click("Save report…");
    bench.wait_for_words("What goes into the report");
    tick(&mut bench.window, "Operating system and processor");
    tick(&mut bench.window, "Settings");
    tick(&mut bench.window, "Settings");
    save(&mut bench);
    let mut package = Package::open(&Folders, &target).unwrap();
    let kinds: Vec<_> = package.facts().iter().map(|fact| fact.kind).collect();
    assert!(!kinds.contains(&PieceKind::System) && kinds.contains(&PieceKind::Settings));
    let hidden = package.check().unwrap().hidden;
    assert!(hidden.iter().any(|own| own.kind == PieceKind::System));
}
