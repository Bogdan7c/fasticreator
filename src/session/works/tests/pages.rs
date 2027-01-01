//! Рисунки и таблицы из файлов: ввоз — одна правка, а за файлом идут вещи всех веток, хотя никто об этом не просил.
use super::*;
use crate::{
    model::ids::TableId,
    session::services::media::{
        fake::{CITIES, SUN, film_with_pages},
        pages::{drawings, tables},
    },
};
use operations::wire::ids::Numbered as _;
use std::path::PathBuf;

/// Так начинается архив, а не таблица.
const BINARY: &str = "PK\u{3}\u{4}\0\0\u{8}\0";
const FEWER: &str = "City;People\nOdesa;1 010 000\n";

struct Shelf {
    folder: TempDir,
}

impl Shelf {
    /// Папка с рисунком и таблицей.
    fn new(name: &str) -> Self {
        let own = Self {
            folder: TempDir::new(name),
        };
        std::fs::write(own.drawing(), SUN).unwrap();
        std::fs::write(own.table(), CITIES).unwrap();
        own
    }

    fn drawing(&self) -> PathBuf {
        self.folder.file("sun.svg")
    }

    fn table(&self) -> PathBuf {
        self.folder.file("cities.csv")
    }

    /// Ряд, у которого открыт монтаж с обеими вещами.
    fn bench(&self) -> Bench {
        let bench = Bench::new();
        let film = film_with_pages(&self.drawing(), &self.table());
        bench.host.open(Opened::new(film)).unwrap();
        bench
    }
}

impl Bench {
    /// Просьба, из которой выходит одна работа.
    fn asks(&self, action: &str, input: Value) -> JobState {
        let answer = self.acts(self.owner, action, input).unwrap();
        let job = answer.get("job").unwrap_or(&answer["jobs"][0]);
        self.ended(JobId(job.as_u64().unwrap()))
    }

    fn in_variant(&self, variant: VariantId) -> Project {
        let project = self.host.project_turn();
        self.host.frozen(project, variant).unwrap().document
    }

    fn rows_in(&self, variant: VariantId) -> usize {
        let document = self.in_variant(variant);
        let table = document.tables().iter().next().unwrap();
        table.sheet().rows().len()
    }

    /// Обход прошёл не один раз, и всё, что из него вышло, сделано.
    pub(super) fn rests(&self) {
        std::thread::sleep(Duration::from_millis(60));
        self.quiet(tables::REFRESH);
    }
}

/// Файл, которого никто не трогал, читают один раз, сколько бы раз на него ни смотрели.
#[test]
fn an_untouched_file_is_read_once() {
    let shelf = Shelf::new("pages-calm");
    let bench = shelf.bench();
    let read = || {
        let kinds = [drawings::REFRESH, tables::REFRESH].into_iter();
        kinds.map(|kind| bench.jobs_of(kind).len()).sum::<usize>()
    };
    bench.until_so("обоих файлов", || read() == 2);
    for _ in 0..3 {
        bench.rests();
    }
    assert_eq!(read(), 2);
}

fn told(state: JobState) -> Value {
    match state {
        JobState::Done { result } => result.unwrap(),
        other => panic!("не вышло: {other:?}"),
    }
}

/// Файл становится вещью за одну правку, и отменяется она одним шагом. Долю кадра меряют по тому кадру, какой есть, когда рисунок ложится.
#[test]
fn a_file_becomes_a_thing_in_one_step() {
    let shelf = Shelf::new("pages-import");
    let bench = Bench::new();
    let before = bench.document();
    let drawing = told(bench.asks(drawings::IMPORT, json!({ "paths": [shelf.drawing()] })));
    let document = bench.document();
    let (graphic, file) = document.drawings().next().unwrap();
    assert_eq!(drawing["graphic"], graphic.id().name());
    assert_eq!(drawing["skipped"], json!([]));
    assert!(file.is_followed);
    let table = told(bench.asks(tables::IMPORT, json!({ "paths": [shelf.table()] })));
    assert_eq!(table["rows"], 2);
    assert_eq!(table["oddities"], json!([]));
    assert_eq!(bench.document().tables().iter().count(), 1);
    let session = bench.host.session();
    for _ in 0..2 {
        session.undo(bench.owner).unwrap();
    }
    assert!(bench.document() == before);
}

/// Битый файл среди других: они легли, а он назван. Просьба одна, и повтор её ничего не прибавляет.
#[test]
fn a_bad_file_does_not_take_its_neighbours_down() {
    let shelf = Shelf::new("pages-many");
    let bench = Bench::new();
    let files = ["one.csv", "bad.csv", "two.csv"].map(|name| shelf.folder.file(name));
    for (file, content) in files.iter().zip([CITIES, BINARY, FEWER]) {
        std::fs::write(file, content).unwrap();
    }
    let input = json!({ "paths": files });
    let answer = bench.acts(bench.owner, tables::IMPORT, input).unwrap();
    let jobs = answer["jobs"].as_array().unwrap().iter();
    let states: Vec<_> = jobs
        .map(|job| bench.ended(JobId(job.as_u64().unwrap())))
        .collect();
    assert_eq!(told(states[0].clone())["rows"], 2);
    assert_eq!(why(&states[1]), reasons::TABLE_UNREADABLE);
    assert_eq!(told(states[2].clone())["rows"], 1);
    let document = bench.document();
    let mut names: Vec<_> = document.tables().iter().map(|own| own.name()).collect();
    names.sort_unstable();
    assert_eq!(names, ["one.csv", "two.csv"]);
}

/// Негодный файл назван причиной, а в проекте от него ничего.
#[test]
fn a_bad_file_is_refused_with_a_reason() {
    let shelf = Shelf::new("pages-bad");
    let bench = Bench::new();
    let before = bench.document();
    let own = |name: &str, content: &str| {
        let file = shelf.folder.file(name);
        std::fs::write(&file, content).unwrap();
        file
    };
    let cases = [
        (
            tables::IMPORT,
            shelf.folder.file("none.csv"),
            reasons::MEDIA_FILE_MISSING,
        ),
        (
            tables::IMPORT,
            shelf.folder.path().to_owned(),
            reasons::MEDIA_NOT_A_FILE,
        ),
        (
            tables::IMPORT,
            own("Book.xlsx", "PK"),
            reasons::TABLE_IS_WORKBOOK,
        ),
        (
            tables::IMPORT,
            own("page.csv", BINARY),
            reasons::TABLE_UNREADABLE,
        ),
        (
            drawings::IMPORT,
            own("words.svg", "not a drawing"),
            reasons::DRAWING_UNREADABLE,
        ),
    ];
    for (action, path, expected) in cases {
        let state = bench.asks(action, json!({ "paths": [path] }));
        assert_eq!(why(&state), expected, "{}", path.display());
    }
    assert!(bench.document() == before);
}

/// Файл сменился — вещи идут за ним во всех ветках, и в той, на которую никто не смотрит. Отменили — служба не спорит, пока файл не сменится снова.
#[test]
fn everything_follows_its_file_in_every_variant() {
    let shelf = Shelf::new("pages-follow");
    let bench = shelf.bench();
    let session = bench.host.session();
    let made = bench.acts(
        bench.owner,
        "variant.make",
        json!({ "name": "Try", "parent": 1 }),
    );
    let other = VariantId(made.unwrap()["id"].as_u64().unwrap());
    bench.rests();
    let before = [VariantId::MAIN, other].map(|own| bench.in_variant(own));
    std::fs::write(shelf.table(), FEWER).unwrap();
    std::fs::write(shelf.drawing(), SUN.replace("ff7a3d", "0000ff")).unwrap();
    for variant in [VariantId::MAIN, other] {
        let print = |document: &Project| document.drawings().next().unwrap().1.print;
        bench.until_so("обновления", || {
            let is_renewed = |own: &Project| print(own) != print(&before[0]);
            bench.rows_in(variant) == 1 && is_renewed(&bench.in_variant(variant))
        });
    }
    bench.rests();
    for _ in 0..2 {
        session.undo(bench.owner).unwrap();
    }
    bench.rests();
    assert!(
        bench.document() == before[0],
        "вернули, а оно снова стало другим"
    );
    assert_eq!(bench.rows_in(other), 1);
    std::fs::write(shelf.table(), "City;People\nLviv;1\nKyiv;2\nOdesa;3\n").unwrap();
    bench.until_so("новой перемены", || {
        bench.rows_in(VariantId::MAIN) == 3
    });
}

/// Файл записали заново, а внутри то же самое: в истории ничего не прибавилось.
#[test]
fn the_same_content_leaves_no_trace_in_history() {
    let shelf = Shelf::new("pages-same");
    let bench = shelf.bench();
    bench.rests();
    let revision = bench.host.revision();
    for _ in 0..3 {
        std::fs::write(shelf.table(), CITIES).unwrap();
        std::fs::write(shelf.drawing(), SUN).unwrap();
        bench.rests();
    }
    assert_eq!(bench.host.revision(), revision);
}

/// Файл пропал: вещь цела, а беда названа, пока он не вернётся. Отвечают по памяти, и каждый род — о своих.
#[test]
fn a_lost_file_is_told_until_it_returns() {
    let shelf = Shelf::new("pages-lost");
    let bench = shelf.bench();
    let problems = |query: &str| {
        let list = bench.reads(bench.owner, query, json!({})).unwrap();
        let list = list.as_array().unwrap().iter();
        let list = list.map(|own| own["refusal"]["reason"].as_str().unwrap().to_owned());
        list.collect::<Vec<_>>()
    };
    bench.rests();
    assert!(problems("table.problems").is_empty());
    std::fs::remove_file(shelf.table()).unwrap();
    bench.until_so("беды", || {
        problems("table.problems") == [reasons::MEDIA_FILE_MISSING]
    });
    assert!(problems("drawing.problems").is_empty());
    assert_eq!(bench.rows_in(VariantId::MAIN), 2);
    std::fs::write(shelf.table(), FEWER).unwrap();
    bench.until_so("возвращения", || {
        bench.rows_in(VariantId::MAIN) == 1
    });
    assert!(problems("table.problems").is_empty());
}

/// Диск одного файла завис: о нём сказано, а второй обновляется как обычно.
#[test]
fn a_dead_disk_does_not_hold_the_other_file() {
    let shelf = Shelf::new("pages-dead");
    let gate = Gate::default();
    let bench = Bench::with({
        let gate = gate.clone();
        move |tools: &mut Tools| {
            tools.media.memory.pages.before_look(move |path| {
                if path.extension().is_some_and(|own| own == "svg") {
                    gate.pass();
                }
            });
        }
    });
    let film = film_with_pages(&shelf.drawing(), &shelf.table());
    bench.host.open(Opened::new(film)).unwrap();
    let trouble = |path: PathBuf| {
        let trouble = bench.engine.pages().trouble(&path);
        trouble.map(|refusal| refusal.reason.unwrap().to_string())
    };
    bench.until_so("слова о диске", || {
        trouble(shelf.drawing()).as_deref() == Some(reasons::MEDIA_DISK_SILENT)
    });
    std::fs::write(shelf.table(), FEWER).unwrap();
    bench.until_so("второго файла", || {
        bench.rows_in(VariantId::MAIN) == 1
    });
    assert_eq!(trouble(shelf.table()), None);
    gate.open();
    bench.until_so("ожившего диска", || {
        trouble(shelf.drawing()).is_none()
    });
}

/// Без права на файлы таблицу не перечитать. А кому можно, тот даёт ей другой файл: таблица прежняя, и дальше она идёт за ним.
#[test]
fn a_program_needs_the_right_to_the_file() {
    let shelf = Shelf::new("pages-rights");
    let bench = shelf.bench();
    let table: TableId = bench.document().tables().iter().next().unwrap().id();
    let guest = bench.guest("helper", &[Right::EditDirectly]);
    let refused = bench.acts(guest, tables::REFRESH, json!({ "table": table.name() }));
    assert_eq!(refused.unwrap_err().missing_right, Some(Right::ReadFiles));

    let other = shelf.folder.file("other.csv");
    std::fs::write(&other, FEWER).unwrap();
    let input = json!({ "path": other, "table": table.name() });
    let relinked = told(bench.asks(tables::REFRESH, input));
    assert_eq!(relinked["table"], table.name());
    let document = bench.document();
    assert_eq!(document.tables().iter().count(), 1);
    let own = document.tables().get(table).unwrap();
    assert_eq!(own.sheet().rows().len(), 1);
    assert_eq!(own.followed_file(), Some(other.as_path()));
    let none = bench.acts(bench.owner, tables::REFRESH, json!({ "table": "table:99" }));
    assert_eq!(
        reason(&none.unwrap_err()),
        operations::reasons::TABLE_NOT_FOUND
    );
}

/// Окно закрывают или уходят из ветки посреди ввоза: работа о том, чего больше нет, ничего не меняет.
#[test]
fn a_file_for_a_lost_variant_changes_nothing() {
    let shelf = Shelf::new("pages-gone");
    let bench = shelf.bench();
    bench.rests();
    let made = bench.acts(
        bench.owner,
        "variant.make",
        json!({ "name": "Try", "parent": 1 }),
    );
    let made = made.unwrap();
    let other = VariantId(made["id"].as_u64().unwrap());
    bench.rests();
    let refused = bench.acts(
        bench.owner,
        tables::IMPORT,
        json!({ "paths": [shelf.table()], "variant": 77 }),
    );
    assert_eq!(reason(&refused.unwrap_err()), reasons::VARIANT_NOT_FOUND);
    let before = bench.document();
    let landed = bench.acts(
        bench.owner,
        tables::IMPORT,
        json!({ "paths": [shelf.table()], "variant": other.0 }),
    );
    let job = JobId(landed.unwrap()["jobs"][0].as_u64().unwrap());
    assert_eq!(told(bench.ended(job))["rows"], 2);
    assert!(bench.document() == before, "легло не в ту ветку");
    assert_eq!(bench.in_variant(other).tables().iter().count(), 2);
}

/// Оба файла перестали читаться.
pub(super) fn forgets_the_former_project(switching: &mut switching::Switching) {
    let shelf = Shelf::new("pages-switched");
    let bench = shelf.bench();
    bench.rests();
    std::fs::write(shelf.drawing(), BINARY).unwrap();
    std::fs::write(shelf.table(), BINARY).unwrap();
    let reads = ["drawing.problems", "table.problems"];
    let deadline = Instant::now() + PATIENCE;
    while reads.iter().any(|query| {
        let told = bench.reads(bench.owner, query, json!({})).unwrap();
        told == json!([])
    }) {
        assert!(Instant::now() < deadline, "беду так и не заметили");
        std::thread::sleep(Duration::from_millis(1));
    }
    let reads = reads.map(|query| (query, json!({})));
    let after = switching.switched(&bench, reads);
    assert_eq!(after, [json!([]), json!([])]);
}
