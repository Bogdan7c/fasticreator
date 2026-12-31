//! Что программа умеет сверх языка правок: действия, долгие работы, чтения и ресурсы — со входом, полями ответа, правами и
//! отказами. Лежит это в `docs/core/program.json`, а сверяет файл с программой `cargo xtask language`: пропавшее чтение или
//! поле ответа меняет файл и роняет проверку.
//!
//! Список не составлен руками: заводится настоящая сессия с теми же портами, что у окна, и описание — это её ответ. Порт,
//! добавленный программе, попадает в файл сам.
use super::{
    ClientSettings, EnginePorts, ProgramPorts,
    project::{Errands, ProjectActions, ProjectHome},
    screen::ScreenPort,
    window::WindowPort,
    works::Choices,
};
use crate::{
    config::BackgroundProgressConfig,
    editor::HistoryLimits,
    model::project::Project,
    shelves::{ShelfPlaces, ShelvesHome, ShelvesPort},
    workspace::{SettingsHome, SettingsPort, WorkspaceSettings, WorkspaceStore},
};
use kernel::Opened;
use lettering::Fonts;
use protocol::{Capability, CapabilityKind, Value};
use std::{collections::BTreeSet, sync::Arc};

/// Ключ запуска, которым программа печатает это описание. Нужен сборке репозитория, а не человеку, поэтому в справке его нет.
pub const FLAG: &str = "--describe-program";

/// Разделы файла. Команды и чтения документа лежат рядом, в `language.json`, поэтому своих разделов тут нет.
const SECTIONS: [(&str, CapabilityKind); 4] = [
    ("actions", CapabilityKind::Action),
    ("jobs", CapabilityKind::Job),
    ("readings", CapabilityKind::Query),
    ("resources", CapabilityKind::Resource),
];

/// Текст для `docs/core/program.json`. Ни настроек, ни полок человека он не читает, видеокарту не занимает.
pub fn description_text() -> anyhow::Result<String> {
    let own = program_capabilities()?;
    let mut told = serde_json::Map::new();
    told.insert(
        "about".to_owned(),
        "Что программа умеет сверх языка правок. Файл собран из кода: cargo xtask language --write."
            .into(),
    );
    for (section, kind) in SECTIONS {
        let mut listed: Vec<&Capability> = own.iter().filter(|one| one.kind == kind).collect();
        // По имени, а не по порядку, в котором заведены порты: перестановка в коде файл не меняет.
        listed.sort_by(|first, second| first.id.cmp(&second.id));
        told.insert(section.to_owned(), serde_json::to_value(listed)?);
    }
    Ok(operations::language::printed(&Value::Object(told)))
}

/// Возможности, которые приносит программа: всё, что называет сессия, кроме языка правок и действий самого ядра.
fn program_capabilities() -> anyhow::Result<Vec<Capability>> {
    let errands = Arc::<Errands>::default();
    let actions = ProjectActions::new(ProjectHome::default(), errands.clone());
    let engine = EnginePorts::absent(Choices::of(|| WorkspaceSettings::default().of_works()))?;
    // Порты окна, а не службы без окна: окно умеет всё то же и ещё своё.
    let program = ProgramPorts::of_window(
        SettingsPort::new(SettingsHome::load(
            WorkspaceStore::nowhere(),
            (&BackgroundProgressConfig::default()).into(),
        )),
        ShelvesPort::new(ShelvesHome::new(
            ShelfPlaces::default(),
            Fonts::shared().clone(),
        )),
        WindowPort::new(Arc::default(), errands),
        ScreenPort::new(Arc::default()),
    );
    let host = super::start(
        Opened::new(Project::new(Default::default())),
        &ClientSettings::default(),
        HistoryLimits::default(),
        Arc::new(actions),
        &engine,
        program,
    )?;
    let of_kernel: BTreeSet<String> = operations::capabilities()
        .into_iter()
        .chain(kernel::own_actions())
        .map(|one| one.id)
        .collect();
    let session = host.session();
    let (all, _) = session.capabilities();
    let own = all.iter().filter(|one| !of_kernel.contains(&one.id));
    Ok(own.cloned().collect())
}
