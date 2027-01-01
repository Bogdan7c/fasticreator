//! Таблица прав действий из §8 договора (`docs/core/contracts.md`) против реестра живой программы. Новая служба без строки в
//! договоре и строка, разошедшаяся с программой, делают проверку красной.
use super::{rights_matrix::host, *};
use protocol::{CapabilityKind, Right};
use std::collections::{BTreeMap, BTreeSet};

/// За этой пометкой в договоре стоит таблица, которую читают.
const MARK: &str = "<!-- права действий: таблицу читает проверка `rights_table` -->";

/// Что договор обещает о каждом названном в таблице имени.
fn promised() -> BTreeMap<String, BTreeSet<Right>> {
    let contracts = include_str!("../../../docs/core/contracts.md");
    let (_, after) = contracts.split_once(MARK).expect("пометка таблицы прав");
    let rows = after
        .trim_start()
        .lines()
        .take_while(|line| line.starts_with('|'));
    let mut promised = BTreeMap::new();
    // Две первые строки — заголовок и черта под ним.
    for row in rows.skip(2) {
        let cells: Vec<_> = row.split('|').map(str::trim).collect();
        let [_, rights, _, names, _] = cells.as_slice() else {
            panic!("в строке таблицы прав не три ячейки: {row}");
        };
        let rights: BTreeSet<Right> = quoted(rights).map(right_of).collect();
        for name in quoted(names) {
            let second = promised.insert(name.to_owned(), rights.clone());
            assert!(second.is_none(), "{name} названо в таблице прав дважды");
        }
    }
    promised
}

/// Всё, что в ячейке взято в обратные кавычки.
fn quoted(cell: &str) -> impl Iterator<Item = &str> {
    cell.split('`').skip(1).step_by(2)
}

fn right_of(name: &str) -> Right {
    let named = serde_json::from_value(serde_json::Value::from(name));
    named.unwrap_or_else(|_| panic!("такого права нет: {name}"))
}

#[test]
fn every_action_of_the_program_stands_in_the_contract() {
    let mut bench = Bench::new();
    let host = host(&mut bench);
    let session = host.session();
    let (all, _) = session.capabilities();
    let mut promised = promised();
    let mut wrong = Vec::new();
    for capability in all {
        let declared: BTreeSet<Right> = capability.rights.iter().copied().collect();
        let row = promised.remove(&capability.id);
        match row {
            Some(row) if row != declared => {
                let id = &capability.id;
                wrong.push(format!(
                    "{id}: в договоре {row:?}, в программе {declared:?}"
                ));
            }
            // Службы объявляют себя работами: без строки не проходит ни действие, ни работа.
            None if matches!(
                capability.kind,
                CapabilityKind::Action | CapabilityKind::Job
            ) =>
            {
                wrong.push(format!("{}: нет строки, права {declared:?}", capability.id));
            }
            _ => {}
        }
    }
    wrong.extend(
        promised
            .into_keys()
            .map(|name| format!("{name}: такого в программе нет")),
    );
    assert!(
        wrong.is_empty(),
        "таблица §8 разошлась:\n{}",
        wrong.join("\n")
    );
}
