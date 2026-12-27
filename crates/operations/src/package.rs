//! Пакет команд: разбор по одной и исполнение над копией документа.
use crate::{
    blame::{Scene, about_subject, references},
    commands::Operation,
    fault::Fault,
    names::Names,
    reasons,
    refusals::{fault_of_command, fault_of_place},
    report::{consequences_of, created_by, touched_name},
    wire::Around,
};
use document::{
    editor::{Basis, DocumentChange, EditorCommand, apply_to},
    model::{
        knowledge::Knowledge,
        project::{Place, Project},
    },
};
use protocol::{Command, Consequence, Named, Refusal, Touched, VariantId};
use std::collections::BTreeSet;

/// Пакет, выполненный над копией снимка. Снимок остаётся прежним: ни версии, ни записи истории у копии нет.
#[derive(Debug, Clone)]
pub struct Performed {
    /// Документ после всех команд. Номера созданного ещё не закреплены: их закрепляет тот, кто выпускает версии.
    pub document: Project,
    /// Команды документа по порядку, с настоящими номерами вместо ссылок на созданное.
    pub commands: Vec<EditorCommand>,
    pub changes: Vec<DocumentChange>,
    pub created: Vec<Named>,
    pub touched: Vec<Touched>,
    pub consequences: Vec<Consequence>,
}

/// Документ, над которым исполняют команды, и то, откуда его берут.
#[derive(Clone, Copy)]
pub struct Stage<'a> {
    pub snapshot: &'a Project,
    pub place: Place,
    /// Ветка: она едет в отчёт вместе с местом.
    pub variant: VariantId,
    pub basis: Basis<'a>,
}

impl Stage<'_> {
    /// Ответы служб, по которым видно монтаж.
    pub(crate) const fn knowledge(&self) -> &Knowledge {
        match self.basis {
            Basis::Final(knowledge) | Basis::AsShown(knowledge) => knowledge,
        }
    }
}

/// Выполняет пакет целиком или не выполняет вовсе. Отказ называет команду, поле и объект.
///
/// Команды идут по порядку, и каждая видит документ после прежних: клип, созданный первой, вторая находит по имени.
pub fn perform(stage: Stage<'_>, commands: &[Command]) -> Result<Performed, Refusal> {
    if commands.is_empty() {
        return Err(Fault::new(reasons::PACKAGE_EMPTY).into());
    }
    let mut performed = Performed {
        document: stage.snapshot.clone(),
        commands: Vec::with_capacity(commands.len()),
        changes: Vec::with_capacity(commands.len()),
        created: Vec::new(),
        touched: Vec::new(),
        consequences: Vec::new(),
    };
    let mut names = Names::default();
    let mut earlier = None;
    for (index, command) in commands.iter().enumerate() {
        let done = perform_one(stage, command, &mut names, &mut earlier, &mut performed);
        done.map_err(|fault| {
            let mut refusal = Refusal::from(fault);
            refusal.command = Some(index);
            refusal
        })?;
    }
    let (before, after) = (stage.snapshot, &performed.document);
    // Созданное первой командой могло уйти вместе со следующей: опустевшая дорожка убирается сама.
    let last = performed.changes.last();
    let difference = after.touched_since(before);
    let alive = last.map(|change| created_by(&difference, before, after, change));
    let alive: BTreeSet<_> = alive.into_iter().flatten().collect();
    let created = names.named().into_iter();
    performed.created = created
        .filter(|named| alive.contains(&named.object))
        .collect();
    let touched = difference.into_iter();
    performed.touched = touched
        .map(|touched| touched_name(touched, stage.variant))
        .collect();
    Ok(performed)
}

fn perform_one(
    stage: Stage<'_>,
    command: &Command,
    names: &mut Names,
    // Документ до предыдущей команды.
    earlier: &mut Option<Project>,
    performed: &mut Performed,
) -> Result<(), Fault> {
    let label = command.created_as.as_deref();
    if label.is_some_and(|label| names.is_taken(label)) {
        return Err(Fault::new(reasons::CREATED_NAME_TAKEN).inside("as"));
    }
    let seen = performed.document.seen_from(stage.place, stage.knowledge());
    let seen = seen.map_err(fault_of_place)?;
    let around = Around::new(&seen, names, stage.knowledge());
    let around = around.after_change_of(earlier.as_ref().unwrap_or(&performed.document));
    let edit = Operation::parse(&command.op, &command.input);
    let edit = edit.and_then(|operation| operation.read(&around));
    let edit = edit.map_err(|fault| about_subject(fault, &command.input))?;
    // Поле виноватого ищут во входе с настоящими номерами: в присланном на месте номера могла быть ссылка.
    let (_, input) = Operation::write(&edit).print();
    let before = performed.document.clone();
    let change = apply_to(
        &mut performed.document,
        stage.place,
        edit.clone(),
        stage.basis,
    );
    let change = change.map_err(|error| {
        let scene = Scene {
            command: &edit,
            input: &input,
            project: &seen,
        };
        fault_of_command(&error, scene)
    })?;
    let after = &performed.document;
    let difference = after.touched_since(&before);
    let named: BTreeSet<_> = references(&input)
        .into_iter()
        .map(|(_, object)| object)
        .collect();
    let consequences = consequences_of(&difference, &change, &named);
    performed.consequences.extend(consequences);
    names.remember(label, created_by(&difference, &before, after, &change));
    performed.commands.push(edit);
    performed.changes.push(change);
    *earlier = Some(before);
    Ok(())
}

/// Записывает команды документа пакетом языка: так правка окна попадает в журнал и к другим клиентам.
pub fn record(commands: &[EditorCommand]) -> Vec<Command> {
    let commands = commands.iter().map(|command| {
        let (op, input) = Operation::write(command).print();
        Command {
            op,
            input,
            created_as: None,
        }
    });
    commands.collect()
}
