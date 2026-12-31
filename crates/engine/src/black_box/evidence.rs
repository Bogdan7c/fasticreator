//! Что программа добавляет в отчёт сверх записей журнала: сборку, машину, проект той версии, настройки, ссылки на входные файлы
//! и рассказ словами. Всё это — из бумаг мига беды ([`Case`]), поэтому относится к одному мгновению.
//!
//! Слова человека, пути и сам проект лежат отдельными кусками: в отчёт они не войдут, пока человек не поставит галочку.
use super::{
    inputs,
    inputs::{Lies, Patience},
    papers::Case,
    words,
};
use document::{
    model::project::Project,
    project_file::{ProjectRecord, Seed, blank, encode},
};
use recorder::{
    Cancel, Evidence, Fact, Limit, Missing, Offer, Period, PieceKind, Sensitivity, Size, WhyMissing,
};
use serde::Serialize;
use serde_json::json;
use std::{
    collections::BTreeSet,
    io::{self, Write},
    sync::{Arc, Mutex, PoisonError},
};

/// Ключ, под которым пакет просит рассказ. Пишется он последним словом: что в отчёт не вошло, известно, только когда выбор сделан.
const STORY: &str = "story";
/// Столько самое большее добавят к рассказу слова о том, чего отчёт не скажет.
const ROOM_FOR_LIMITS: u64 = 4 << 10;

struct Ready {
    offer: Offer,
    content: Vec<u8>,
}

/// Всё, что программа прикладывает к одному отчёту.
pub(super) struct Report {
    facts: Vec<Fact>,
    pieces: Vec<Ready>,
    missing: Vec<Missing>,
    /// Что случилось, когда и почему — фразами страницы. Фразы составляет окно.
    story: String,
    /// Чего по выбранному составу сказать нельзя.
    limits: Mutex<Vec<Limit>>,
}

impl Report {
    /// Готовит всё заранее: размер каждого куска человек видит до записи. Читает входные файлы, поэтому зовут её в фоне.
    pub fn of(case: &Case, story: String, patience: &Patience) -> Self {
        let mut report = Self {
            facts: program_facts(case),
            pieces: Vec::new(),
            missing: Vec::new(),
            story,
            limits: Mutex::default(),
        };
        report.add_settings(case);
        match &case.past {
            Some(past) => {
                report.add_project(past);
                report.add_inputs(past, case, patience);
            }
            None => {
                let absent = [
                    PieceKind::Document,
                    PieceKind::Outline,
                    PieceKind::Inputs,
                    PieceKind::Seeds,
                ];
                for kind in absent {
                    report.lacks(kind, WhyMissing::NotProvided);
                }
            }
        }
        report
    }

    /// Выбор сделан: рассказ назовёт, чего по нему сказать нельзя.
    pub fn close(&self, limits: Vec<Limit>) {
        *self.limits.lock().unwrap_or_else(PoisonError::into_inner) = limits;
    }

    fn lacks(&mut self, kind: PieceKind, why: WhyMissing) {
        self.missing.push(Missing { kind, why });
    }

    fn add(&mut self, offer: Offer, content: Vec<u8>) {
        let size = Size::Exactly(content.len() as u64);
        let offer = Offer { size, ..offer };
        self.pieces.push(Ready { offer, content });
    }

    fn add_json(&mut self, offer: Offer, content: &impl Serialize) {
        match serde_json::to_vec_pretty(content) {
            Ok(content) => self.add(offer, content),
            Err(error) => self.failed(offer.kind, &error),
        }
    }

    fn failed(&mut self, kind: PieceKind, why: &dyn std::fmt::Debug) {
        eprintln!("black box: кусок отчёта {} не готов: {why:?}", kind.name());
        self.lacks(kind, WhyMissing::Failed);
    }

    fn add_settings(&mut self, case: &Case) {
        let (private, plain): (Vec<_>, Vec<_>) =
            case.settings.iter().partition(|own| own.is_private);
        let plain = plain.into_iter();
        let facts = plain.map(|own| fact(PieceKind::Settings, &own.name, &own.value));
        self.facts.extend(facts);
        if !private.is_empty() {
            let named: serde_json::Map<_, _> = private
                .into_iter()
                .map(|own| (own.name.clone(), own.value.clone().into()))
                .collect();
            let about = [
                Sensitivity::Settings,
                Sensitivity::FilePaths,
                Sensitivity::FreeText,
            ];
            let offer = offer("settings", PieceKind::Settings, "json", &about);
            let title = "Settings with your own names and folders".to_owned();
            self.add_json(Offer { title, ..offer }, &named);
        }
    }

    fn add_project(&mut self, past: &kernel::Past) {
        let whole = &past.whole;
        let mut seeds = Vec::new();
        self.add_outline("main", None, &whole.document, &mut seeds);
        for own in &whole.variants.list {
            self.add_outline(&own.id.to_string(), Some(own.id), &own.document, &mut seeds);
        }
        if seeds.is_empty() {
            let none = fact(PieceKind::Seeds, "random motion", "the project has none");
            self.facts.push(none);
        } else {
            let told: Vec<_> = seeds
                .iter()
                .map(|(branch, seed)| json!({ "branch": branch, "place": seed.place, "value": seed.value }))
                .collect();
            let technical = [Sensitivity::Technical];
            self.add_json(offer("seeds", PieceKind::Seeds, "json", &technical), &told);
        }
        let record = ProjectRecord::of_project(&whole.document, None);
        match encode(record.with_variants(&whole.variants)) {
            Ok(content) => {
                let about = [
                    Sensitivity::ProjectText,
                    Sensitivity::FilePaths,
                    Sensitivity::FreeText,
                ];
                let offer = offer("project", PieceKind::Document, "fcreator", &about);
                self.add(offer, content);
            }
            Err(error) => self.failed(PieceKind::Document, &error),
        }
    }

    fn add_outline(
        &mut self,
        key: &str,
        branch: Option<u64>,
        document: &Project,
        seeds: &mut Vec<(String, Seed)>,
    ) {
        match blank(document) {
            Ok(blanked) => {
                seeds.extend(blanked.seeds.into_iter().map(|seed| (key.to_owned(), seed)));
                let key = format!("outline-{key}");
                let mut offer = offer(&key, PieceKind::Outline, "json", &[Sensitivity::Technical]);
                if let Some(branch) = branch {
                    offer.title = format!("Structure of branch {branch}, without names and texts");
                }
                self.add(offer, blanked.text);
            }
            Err(error) => self.failed(PieceKind::Outline, &error),
        }
    }

    fn add_inputs(&mut self, past: &kernel::Past, case: &Case, patience: &Patience) {
        let document = &past.whole.document;
        let links = inputs::links(document, case.at, patience);
        let unread = |link: &inputs::InputLink| {
            matches!(
                link.state,
                Lies::Missing | Lies::NoAccess | Lies::NeverLinked | Lies::NotInTime
            )
        };
        if links.iter().any(unread) {
            self.lacks(PieceKind::Inputs, WhyMissing::NoAccess);
        }
        let told = json!({
            "project_version": past.revision,
            // Не тот миг — так и сказано: разбирающий не примет поздний монтаж за тот, что был.
            "is_of_that_moment": past.is_exact,
            "files": links,
        });
        let technical = [Sensitivity::Technical];
        self.add_json(
            offer("inputs", PieceKind::Inputs, "json", &technical),
            &told,
        );
        let prints = inputs::prints(&links);
        if !prints.is_empty() {
            let about = [Sensitivity::Fingerprints];
            let offer = offer("input-prints", PieceKind::Inputs, "json", &about);
            let title = "Fingerprints of the source files".to_owned();
            self.add_json(Offer { title, ..offer }, &prints);
        }
        if !links.is_empty() {
            let about = [Sensitivity::FilePaths, Sensitivity::ProjectText];
            let offer = offer("input-names", PieceKind::Inputs, "json", &about);
            let title = "Names and places of the source files".to_owned();
            self.add_json(Offer { title, ..offer }, &inputs::names(document));
        }
    }

    /// Обычный текст, который человек прочтёт без инструмента.
    fn text(&self) -> String {
        let mut text = self.story.clone();
        text.push_str("\n\nWhere it happened\n");
        let told = |kind| {
            matches!(
                kind,
                PieceKind::Build | PieceKind::System | PieceKind::Driver
            )
        };
        for fact in self.facts.iter().filter(|fact| told(fact.kind)) {
            text.push_str(&format!("- {}: {}\n", fact.name, fact.value));
        }
        let limits = self.limits.lock().unwrap_or_else(PoisonError::into_inner);
        if !limits.is_empty() {
            text.push_str("\nWhat this report cannot tell\n");
            for limit in limits.iter() {
                text.push_str(&format!("- {}\n", words::limit(limit)));
            }
        }
        text.push_str(
            "\nThe other files here are the machine records of the same moments. This text itself holds nothing from \
             your project. manifest.json lists every file, what was left out and why.\n",
        );
        text
    }
}

impl Evidence for Report {
    fn facts(&self) -> Vec<Fact> {
        self.facts.clone()
    }

    fn offers(&self, _: Period) -> Vec<Offer> {
        let about = [Sensitivity::Technical, Sensitivity::SystemDetails];
        let story = Offer {
            size: Size::AtMost(self.text().len() as u64 + ROOM_FOR_LIMITS),
            ..offer(STORY, PieceKind::Log, "txt", &about)
        };
        let ready = self.pieces.iter().map(|ready| ready.offer.clone());
        std::iter::once(story).chain(ready).collect()
    }

    fn missing(&self) -> Vec<Missing> {
        let mut told = BTreeSet::new();
        let missing = self.missing.iter();
        let missing = missing.filter(|own| told.insert((own.kind.name(), own.why.name())));
        missing.copied().collect()
    }

    fn write(&self, key: &str, to: &mut dyn Write, _: &Cancel) -> io::Result<()> {
        if key == STORY {
            return to.write_all(self.text().as_bytes());
        }
        let ready = self.pieces.iter().find(|ready| ready.offer.key == key);
        let ready = ready.ok_or_else(|| {
            let absent = format!("куска `{key}` у программы нет");
            io::Error::new(io::ErrorKind::NotFound, absent)
        })?;
        to.write_all(&ready.content)
    }
}

fn offer(key: &str, kind: PieceKind, extension: &str, about: &[Sensitivity]) -> Offer {
    Offer {
        key: key.to_owned(),
        kind,
        title: words::piece(kind).to_owned(),
        format: match extension {
            "txt" => "plain text".to_owned(),
            "fcreator" => "Fasticreator project".to_owned(),
            _ => "JSON".to_owned(),
        },
        extension: extension.to_owned(),
        sensitivity: about.iter().copied().collect(),
        size: Size::Unknown,
    }
}

fn fact(kind: PieceKind, name: &str, value: &str) -> Fact {
    Fact {
        kind,
        name: name.to_owned(),
        value: value.to_owned(),
    }
}

fn program_facts(case: &Case) -> Vec<Fact> {
    let built = if cfg!(debug_assertions) {
        "for development"
    } else {
        "for release"
    };
    let mut facts = vec![
        fact(PieceKind::Build, "editor", env!("CARGO_PKG_VERSION")),
        fact(PieceKind::Build, "built", built),
        fact(
            PieceKind::Build,
            "protocol",
            &format!("{:?}", protocol::VERSION),
        ),
        fact(PieceKind::System, "system", std::env::consts::OS),
        fact(PieceKind::System, "processor", std::env::consts::ARCH),
    ];
    if let Some(name) = system_name() {
        facts.push(fact(PieceKind::System, "system name", &name));
    }
    if let Ok(threads) = std::thread::available_parallelism() {
        let threads = threads.to_string();
        facts.push(fact(PieceKind::System, "processor threads", &threads));
    }
    if let Some(card) = &case.card {
        facts.push(fact(PieceKind::Driver, "video card", &card.name));
        facts.push(fact(PieceKind::Driver, "driver", &card.driver));
    }
    let libraries = media_engine::versions::libraries();
    let libraries = libraries.iter();
    facts.extend(libraries.map(|(name, version)| fact(PieceKind::Tools, name, version)));
    facts
}

/// Как систему зовут её создатели и какое у неё ядро. Другие системы об этом так просто не говорят.
fn system_name() -> Option<String> {
    let about = std::fs::read_to_string("/etc/os-release").ok()?;
    let name = about
        .lines()
        .find_map(|line| line.strip_prefix("PRETTY_NAME="))?;
    let kernel = std::fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
    Some(format!(
        "{}, kernel {}",
        name.trim_matches('"'),
        kernel.trim()
    ))
}

/// Бумаг у происшествия нет: их берут, когда его закрепляют, а это было до того, как о бумагах узнали.
pub(super) fn without_papers() -> Arc<Case> {
    Arc::new(Case {
        at: std::time::SystemTime::now(),
        past: None,
        settings: Arc::default(),
        card: None,
    })
}
