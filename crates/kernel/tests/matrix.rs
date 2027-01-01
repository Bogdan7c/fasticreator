//! Права действий самой сессии объявлены явно: новое действие без строки здесь и право, снятое с действия, делают проверку
//! красной. Всю программу с её портами проверяет такая же матрица на стороне окна.
#![allow(clippy::unwrap_used)]
use protocol::{CapabilityKind, Right};
use std::collections::BTreeMap;

const OWN: &[(&str, &[Right])] = &[
    ("history.list", &[Right::ReadProject]),
    ("history.revert", &[Right::EditOwnVariant]),
    // Свою работу отменяет тот, кто её заказал, чужую — только владелец.
    ("job.cancel", &[]),
    ("variant.accept", &[Right::Merge, Right::ReadProject]),
    ("variant.choose", &[Right::ReadProject]),
    ("variant.compare", &[Right::ReadProject]),
    ("variant.list", &[Right::ReadProject]),
    ("variant.make", &[Right::EditOwnVariant, Right::ReadProject]),
    ("variant.remove", &[Right::EditOwnVariant]),
    ("variant.rename", &[Right::EditOwnVariant]),
];

#[test]
fn every_action_of_the_kernel_names_its_rights() {
    let own = kernel::own_actions();
    let found: BTreeMap<&str, &[Right]> = own
        .iter()
        .map(|own| (own.id.as_str(), own.rights.as_slice()))
        .collect();
    assert_eq!(found, OWN.iter().copied().collect());
}

/// У команд и чтений языка право по одному на весь род: чью ветку правят, решает ядро.
#[test]
fn every_command_edits_and_every_reading_reads() {
    for capability in operations::capabilities() {
        let expected = match capability.kind {
            CapabilityKind::Command => Right::EditOwnVariant,
            _ => Right::ReadProject,
        };
        assert_eq!(capability.rights, [expected], "{}", capability.id);
    }
}
