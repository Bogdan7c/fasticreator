//! Действие над всем проектом не становится правкой своей ветки, где бы клиент ни стоял. Права на него спрашивают без ветки:
//! ни своя, ни выданная на одну ветку его не открывают.
#![allow(clippy::unwrap_used, clippy::panic)]
mod common;

use common::{
    allow,
    desk::{Client, Desk, MAIN, capability, film, settings},
};
use kernel::*;
use protocol::*;
use serde_json::json;
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

const REPLACE: &str = "test.replace";

/// Меняет весь проект: здесь только считает, сколько раз до него дошло.
#[derive(Default)]
struct Replaces(AtomicU64);

impl Replaces {
    fn count(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

impl Actions for Replaces {
    fn list(&self) -> Vec<Capability> {
        let rights = vec![Right::EditDirectly];
        vec![Capability {
            rights_by_input: Vec::new(),
            acts_on: ActsOn::Whole,
            ..capability(REPLACE, CapabilityKind::Action, rights)
        }]
    }

    fn perform(&self, _: &Asked, _: &str, _: &Value) -> Result<Acted, Refusal> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(Acted::Done(Value::Null))
    }
}

const JOURNAL: &str = "test.journal";

/// Журнал программы: веток он не различает.
struct Journal;

impl Readings for Journal {
    fn list(&self) -> Vec<Capability> {
        let rights = vec![Right::ReadTelemetry];
        vec![Capability {
            rights_by_input: Vec::new(),
            acts_on: ActsOn::Whole,
            ..capability(JOURNAL, CapabilityKind::Query, rights)
        }]
    }

    fn read(&self, asked: &ReadingAsked<'_>) -> Result<Reading, Refusal> {
        assert_eq!(asked.frozen.variant, MAIN);
        Ok(Reading {
            items: json!(["all"]),
            next: None,
        })
    }
}

fn missing(client: &Client, key: &str) -> Option<Right> {
    let refusal = client.act(key, REPLACE, Value::Null).unwrap_err();
    assert_eq!(refusal.code, RefusalCode::Forbidden, "{refusal:?}");
    refusal.missing_right
}

/// Кто может только предлагать, стоя в своей ветке, проекта не заменит.
#[test]
fn standing_at_home_does_not_open_the_whole_project() {
    let replaces = Arc::<Replaces>::default();
    let desk = Desk::acting(replaces.clone());
    let rights = vec![allow(Right::ReadProject), allow(Right::EditOwnVariant)];
    let helper = desk.join("helper", rights);
    assert_eq!(missing(&helper, "from main"), Some(Right::EditDirectly));
    let own = helper.branch("own");
    helper.choose("choose", own).unwrap();
    assert_eq!(missing(&helper, "from home"), Some(Right::EditDirectly));
    assert_eq!(replaces.count(), 0);
}

/// Чтение обо всей программе: права на него нужны без ветки, и о том, какие ветки есть, оно не говорит.
#[test]
fn a_reading_of_the_whole_program_does_not_tell_about_branches() {
    let desk = Desk::on(film(), settings(), |ports| Ports {
        readings: Arc::new(Journal),
        ..ports
    });
    let made = desk.owner().branch("human");
    let within = Grant {
        scope: Scope {
            variants: vec![made],
            ..Scope::default()
        },
        ..allow(Right::ReadTelemetry)
    };
    let guest = desk.join("guest", vec![within]);
    let refused = guest.read_in(made, JOURNAL, json!({})).unwrap_err();
    assert_eq!(refused.missing_right, Some(Right::ReadTelemetry));
    let watcher = desk.join("watcher", vec![allow(Right::ReadTelemetry)]);
    let page = |variant| watcher.read_in(variant, JOURNAL, json!({})).unwrap();
    // Есть такая ветка или нет, ответ один.
    assert_eq!(page(made), page(VariantId(77)));
    assert_eq!(page(made).place, Place::root(MAIN));
}

/// Право править одну ветку — не право на весь проект, какую бы ветку клиент ни показывал.
#[test]
fn a_right_to_one_branch_is_not_a_right_to_all_of_them() {
    let replaces = Arc::<Replaces>::default();
    let desk = Desk::acting(replaces.clone());
    let made = desk.owner().branch("human");
    let within = Grant {
        scope: Scope {
            variants: vec![made],
            ..Scope::default()
        },
        ..allow(Right::EditDirectly)
    };
    let guest = desk.join("guest", vec![allow(Right::ReadProject), within]);
    guest.choose("choose", made).unwrap();
    assert_eq!(missing(&guest, "narrow"), Some(Right::EditDirectly));
    assert_eq!(replaces.count(), 0);
    let wide = vec![allow(Right::ReadProject), allow(Right::EditDirectly)];
    let editor = desk.join("editor", wide);
    editor.act("wide", REPLACE, json!(null)).unwrap();
    assert_eq!(replaces.count(), 1);
    assert_eq!(editor.revision_of(MAIN), desk.owner().revision_of(MAIN));
}
