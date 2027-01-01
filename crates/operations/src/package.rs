//! Пакет команд: разбор по одной и рассказ о том, что вышло.
//!
//! Исполняет пакет сам документ, и путь у правки один: проба, правка от прежней версии и правка окна идут через его
//! [`Batch`]. Здесь присланное читают поверх того, что оставили прошлые команды, и запоминают, что они создали.
use crate::{
    blame::{Scene, about_subject, in_usual_field, references},
    commands::Operation,
    fault::Fault,
    names::Names,
    reasons,
    refusals::{fault_of_command, fault_of_package},
    report::{consequences_of, created_by, note_contents, touched_name},
    wire::Around,
};
use document::{
    editor::{Basis, Batch, CommandError, DocumentChange, EditorCommand, apply_batch_to},
    model::{
        knowledge::Knowledge,
        project::{Place, Project},
    },
};
use protocol::{Command, Consequence, Named, ObjectId, Refusal, Touched, VariantId};
use std::collections::BTreeSet;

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

/// Отказ пакету. Номер есть, когда виновата одна из команд, а не их общий итог.
#[derive(Debug, Clone, PartialEq)]
pub struct PackageFault {
    command: Option<usize>,
    fault: Fault,
}

impl PackageFault {
    /// Когда команда в пакете одна, за общий итог отвечает она: клиенту называют её номер и поле с виноватым.
    #[must_use]
    pub fn of(self, commands: &[Command]) -> Self {
        let (None, [only]) = (self.command, commands) else {
            return self;
        };
        let named = references(&only.input);
        let guilty = named.iter().find(|(_, object)| self.fault.is_about(object));
        let fault = match guilty {
            Some((path, _)) => self.fault.at_path(path),
            None => in_usual_field(self.fault, &only.input).0,
        };
        Self {
            command: Some(0),
            fault,
        }
    }
}

impl From<Fault> for PackageFault {
    fn from(fault: Fault) -> Self {
        Self {
            command: None,
            fault,
        }
    }
}

impl From<CommandError> for PackageFault {
    fn from(cause: CommandError) -> Self {
        fault_of_package(&cause).into()
    }
}

impl From<PackageFault> for Refusal {
    fn from(package: PackageFault) -> Self {
        let mut refusal = Self::from(package.fault);
        refusal.command = package.command;
        refusal
    }
}

/// Что было в пакете: команды документа и то, как клиент назвал созданное.
#[derive(Debug, Clone, Default)]
pub struct Account {
    /// Команды документа по порядку, с настоящими номерами вместо ссылок на созданное.
    pub commands: Vec<EditorCommand>,
    names: Names,
    /// Объекты, которые команды назвали сами: об их уходе отдельно не говорят.
    named: BTreeSet<ObjectId>,
}

/// Что вышло из пакета, на языке клиента.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    pub created: Vec<Named>,
    pub touched: Vec<Touched>,
    pub consequences: Vec<Consequence>,
}

impl Account {
    /// Сверяет документ до пакета и после: созданное первой командой могло уйти вместе со следующей, а опустевшая дорожка
    /// уходит сама, когда пакет кончился.
    pub fn report(
        &self,
        (before, after): (&Project, &Project),
        change: &DocumentChange,
        variant: VariantId,
    ) -> Report {
        let difference = after.touched_since(before);
        let alive: BTreeSet<_> = created_by(&difference, before, after, change)
            .into_iter()
            .collect();
        let created = self.names.named().into_iter();
        let consequences = consequences_of(&difference, change, &self.named);
        let touched = difference.into_iter();
        let mut touched: Vec<_> = touched.map(|own| touched_name(own, variant)).collect();
        note_contents(&mut touched, (before, after), variant);
        Report {
            created: created
                .filter(|named| alive.contains(&named.object))
                .collect(),
            consequences,
            touched,
        }
    }
}

/// Пакет, выполненный над копией снимка. Снимок остаётся прежним: ни версии, ни записи истории у копии нет.
#[derive(Debug, Clone)]
pub struct Performed {
    /// Документ после всех команд. Номера созданного ничьи: закрепляет их тот, кто выпускает версии.
    pub document: Project,
    pub change: DocumentChange,
    /// Команды документа по порядку, с настоящими номерами вместо ссылок на созданное.
    pub commands: Vec<EditorCommand>,
    pub report: Report,
}

/// Выполняет пакет целиком над копией или не выполняет вовсе. Отказ называет команду, поле и объект.
pub fn perform(stage: Stage<'_>, commands: &[Command]) -> Result<Performed, Refusal> {
    let Stage {
        snapshot,
        place,
        variant,
        basis,
    } = stage;
    let done = apply_batch_to(snapshot, place, basis, |batch| run(batch, commands));
    let (edited, account) = done.map_err(|package: PackageFault| package.of(commands))?;
    let report = account.report((snapshot, &edited.document), &edited.change, variant);
    Ok(Performed {
        document: edited.document,
        change: edited.change,
        commands: account.commands,
        report,
    })
}

/// Исполняет присланный пакет поверх документа. Команды идут по порядку, и каждая видит документ после прежних: клип,
/// созданный первой, вторая находит по имени. Рассказывать о пакете можно, когда документ его закончит.
pub fn run(batch: &mut Batch, commands: &[Command]) -> Result<Account, PackageFault> {
    if commands.is_empty() {
        return Err(Fault::new(reasons::PACKAGE_EMPTY).into());
    }
    let mut account = Account::default();
    // Весь проект до предыдущей команды и до этой.
    let mut now = batch.whole();
    let mut earlier = now.clone();
    for (index, command) in commands.iter().enumerate() {
        run_one(batch, command, &mut account, (&earlier, &now)).map_err(|fault| PackageFault {
            command: Some(index),
            fault,
        })?;
        earlier = std::mem::replace(&mut now, batch.whole());
    }
    Ok(account)
}

fn run_one(
    batch: &mut Batch,
    command: &Command,
    account: &mut Account,
    (earlier, before): (&Project, &Project),
) -> Result<(), Fault> {
    let label = command.created_as.as_deref();
    if label.is_some_and(|label| account.names.is_taken(label)) {
        return Err(Fault::new(reasons::CREATED_NAME_TAKEN).inside("as"));
    }
    let seen = batch.document().map_err(|gone| fault_of_package(&gone))?;
    let seen = seen.clone();
    let around = Around::new(&seen, &account.names, batch.knowledge());
    let around = around.after_change_of(earlier);
    let edit = Operation::parse(&command.op, &command.input);
    let edit = edit.and_then(|operation| operation.read(&around));
    let edit = edit.map_err(|fault| about_subject(fault, &command.input))?;
    // Поле виноватого ищут во входе с настоящими номерами: в присланном на месте номера могла быть ссылка.
    let (_, input) = Operation::write(&edit).print();
    let change = batch.take(edit.clone()).cloned().map_err(|error| {
        let scene = Scene {
            command: &edit,
            input: &input,
            project: &seen,
        };
        fault_of_command(&error, scene)
    })?;
    let after = batch.whole();
    let difference = after.touched_since(before);
    let created = created_by(&difference, before, &after, &change);
    account.names.remember(label, created);
    let named = references(&input).into_iter().map(|(_, object)| object);
    account.named.extend(named);
    account.commands.push(edit);
    Ok(())
}

/// Как назвать пакет в событии и в истории: операции по порядку, одинаковые подряд — один раз. Слова к ним придумывает тот,
/// кто показывает.
///
/// Группа называется по своим частям. Иначе шаг, который окно завернуло в группу, и тот же шаг программы назывались бы
/// по-разному.
pub fn label_of(commands: &[EditorCommand]) -> String {
    let mut label = Vec::new();
    add_names(commands, &mut label);
    label.join(", ")
}

fn add_names(commands: &[EditorCommand], label: &mut Vec<&'static str>) {
    for command in commands {
        match command {
            // Пустой группе называть нечего: она остаётся собой.
            EditorCommand::Group(parts) if !parts.is_empty() => add_names(parts, label),
            own => {
                let name = Operation::write(own).name();
                if label.last() != Some(&name) {
                    label.push(name);
                }
            }
        }
    }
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
