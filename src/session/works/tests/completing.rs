//! Итог, который дописывают к прежней правке: отменяются они вместе, но только если между ними никто не правил.
use super::*;
use crate::model::{project::Place, time::TICKS_PER_SECOND};
use craft::PriorEdit;
use document::editor::CommandOutcome;
use kernel::WhileInHand;

/// Служба, которая дописывает к названной правке метку.
struct Attaching;

#[derive(serde::Deserialize, schemars::JsonSchema)]
struct AttachInput {
    after: PriorEdit,
}

/// Где встанет её метка.
fn own_mark() -> Time {
    Time::from_ticks(2 * TICKS_PER_SECOND)
}

impl craft::Craft for Attaching {
    type Input = AttachInput;
    type Errand = PriorEdit;

    fn described(&self) -> craft::Described {
        craft::Described {
            id: "marker.attach",
            summary: "Дописывает метку.",
            rights: &[Right::EditDirectly],
            history: HistoryEffect::OneStep,
            ..Listening.described()
        }
    }

    fn order(
        &self,
        input: AttachInput,
        asking: &Asking<'_>,
    ) -> Result<craft::Ordered<PriorEdit>, Refusal> {
        Ok(craft::Ordered::about(asking.frozen()?, input.after))
    }

    /// Сама она ни за что не берётся.
    fn will_not_retry(&self, _: &str, _: &tools::Memory, _: &Refusal) {}

    fn inputs(&self, _: &PriorEdit, _: &Project, _: &Knowledge) -> craft::Inputs {
        craft::Inputs::none("ей нечего читать")
    }

    fn make(&self, after: &PriorEdit, _: &underway::Underway<'_>) -> Result<craft::Made, Refusal> {
        Ok(craft::Made::edit(craft::Edit {
            place: Place::MAIN,
            while_in_hand: WhileInHand::GoesBeside,
            completes: Some(*after),
            told: Box::new(|_| Default::default()),
            last_look: Box::new(|| Ok(())),
            commands: Box::new(|batch| {
                batch.take(EditorCommand::AddMarker { at: own_mark() })?;
                Ok(())
            }),
        }))
    }

    fn trial(&self) -> proof::Trial {
        // Подстава: её саму не проверяют.
        proof::Trial::StandIn
    }
}

/// Версию заказчику вернула его же команда, и служба дописывает именно к ней. Успел между ними кто-то ещё — у итога своя отмена, а постороннее остаётся.
#[test]
fn a_result_completes_only_the_edit_it_was_ordered_for() {
    for is_interrupted in [false, true] {
        let bench = Bench::serving(Arc::new(Of(Attaching)), |_| ());
        let before = bench.document();
        let session = bench.host.session();
        let command = EditorCommand::AddMarker {
            at: Time::from_ticks(TICKS_PER_SECOND),
        };
        let own: CommandOutcome = session.apply(bench.owner, Place::MAIN, command).unwrap();
        if is_interrupted {
            bench.turns_down();
        }
        let expected = if is_interrupted {
            bench.document()
        } else {
            before
        };
        let input = json!({ "after": PriorEdit::of(&own).unwrap() });
        let job = bench.orders(bench.owner, "marker.attach", input);
        assert!(matches!(bench.ended(job), JobState::Done { .. }));
        assert_ne!(bench.document(), expected);
        bench.undoes();
        assert_eq!(bench.document(), expected, "помешали: {is_interrupted}");
    }
}

/// Команда ничего не изменила или была шагом жеста: версию ей вернули прежнюю, от чужой ей правки. Продолжить такую нельзя: отмена сняла бы вместе с итогом постороннее.
#[test]
fn an_edit_that_changed_nothing_is_never_completed() {
    let bench = Bench::new();
    let session = bench.host.session();
    let mark = |seconds: i64| EditorCommand::AddMarker {
        at: Time::from_ticks(seconds * TICKS_PER_SECOND),
    };
    let apply = |command| session.apply(bench.owner, Place::MAIN, command).unwrap();
    let first = apply(mark(1));
    assert!(PriorEdit::of(&first).is_some());
    let volume = || EditorCommand::SetTrackState {
        track: bench.track,
        state: TrackState::Volume(Volume::from_db(-3.0)),
    };
    assert!(PriorEdit::of(&apply(volume())).is_some());
    let same = apply(volume());
    let shown = session.view(bench.owner).unwrap().revision.value();
    assert_eq!(same.revision().value(), shown);
    assert_eq!(PriorEdit::of(&same), None);
}
