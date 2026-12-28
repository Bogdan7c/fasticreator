//! Действие программы о названной ветке: права сверяют в ней, и действию достаётся она же, а работа живёт, пока ветка ей нужна.
#![allow(clippy::unwrap_used, clippy::panic)]
mod common;

use common::{
    allow,
    desk::{Client, Desk, MAIN, capability},
};
use kernel::*;
use protocol::*;
use serde_json::json;
use std::sync::{Arc, Mutex};

const RENDER: &str = "test.render";

/// Рисует ветку, которую назвали во входе, и помнит, какую ему дали.
#[derive(Default)]
struct Renders(Mutex<Vec<VariantId>>);

impl Actions for Renders {
    fn list(&self) -> Vec<Capability> {
        vec![capability(RENDER, CapabilityKind::Job, vec![Right::Export])]
    }

    fn variant_of(&self, _: &str, input: &Value) -> Option<VariantId> {
        input["variant"].as_u64().map(VariantId)
    }

    fn perform(&self, asked: &Asked, _: &str, input: &Value) -> Result<Acted, Refusal> {
        self.0.lock().unwrap().push(asked.variant);
        let mut order = JobOrder::new("render", Priority::Background);
        order.input = Some(JobInput {
            variant: asked.variant,
            revision: Revision(1),
        });
        if input["own"] == true {
            order.result = ResultIs::OnItsOwn;
        }
        Ok(Acted::Ordered(Box::new(order)))
    }
}

fn render(client: &Client, key: &str, input: Value) -> Result<JobId, Refusal> {
    let output = client.act(key, RENDER, input)?;
    Ok(JobId(output["job"].as_u64().unwrap()))
}

/// Выводить можно только ветку, на которую есть право. Какую клиент при этом показывает, не важно, а неназванная — та, что показана.
#[test]
fn rights_are_checked_in_the_variant_that_was_named() {
    let renders = Arc::<Renders>::default();
    let desk = Desk::acting(renders.clone());
    let ann = desk.editor("ann");
    let made = ann.branch("bright");
    let own = Scope {
        variants: vec![made],
        ..Scope::default()
    };
    let grants = [Right::ReadProject, Right::Export].map(|right| Grant {
        scope: own.clone(),
        ..allow(right)
    });
    let guest = desk.join("guest", grants.to_vec());
    guest.choose("choose", made).unwrap();
    let refused = render(&guest, "main", json!({ "variant": MAIN })).unwrap_err();
    assert_eq!(refused.code, RefusalCode::Forbidden);
    assert_eq!(*renders.0.lock().unwrap(), []);
    render(&guest, "named", json!({ "variant": made })).unwrap();
    render(&guest, "shown", json!({})).unwrap();
    assert_eq!(*renders.0.lock().unwrap(), [made, made]);
    let nowhere = render(&ann, "nowhere", json!({ "variant": 99 })).unwrap_err();
    assert_eq!(nowhere.reason.as_deref(), Some(reasons::VARIANT_NOT_FOUND));
}

/// Ветку убрали: посчитанное для неё никому не нужно, а видео по своему снимку дописывают.
#[test]
fn a_removed_variant_stops_only_what_needs_it() {
    let desk = Desk::acting(Arc::<Renders>::default());
    let ann = desk.editor("ann");
    let made = ann.branch("bright");
    let bound = render(&ann, "bound", json!({ "variant": made })).unwrap();
    let own = render(&ann, "own", json!({ "variant": made, "own": true })).unwrap();
    ann.drop_branch("drop", made).unwrap();
    let state = |job| {
        let jobs = ann.situation().jobs.into_iter();
        jobs.filter(|own| own.id == job).map(|own| own.state).next()
    };
    assert!(matches!(state(bound), Some(JobState::Failed { .. })));
    assert!(matches!(state(own), Some(JobState::Queued { .. })));
}
