//! Кого пускать, из командной строки: завести коннектор, поменять секрет, отключить, убрать. Список тот же, что у окна, и
//! запущенный редактор узнаёт о переменах сам.
use super::{
    BAD_USAGE,
    args::{Extras, level_named, level_word, value},
    store,
};
use crate::{
    model::{project::Project, settings::ProjectSettings},
    session::{
        ClientSettings, EnginePorts, ProgramPorts,
        door::{ConnectorView, DoorAction, DoorAnswer, DoorDesk, Level, OwnerIs, Profile},
        project::{Errands, ProjectActions, ProjectHome},
        works::Choices,
    },
    workspace::WorkspaceSettings,
};
use kernel::Opened;
use protocol::ConnectorId;
use std::{path::PathBuf, process::ExitCode, slice::Iter, sync::Arc};

const USAGE: &str = "\
Usage: fasticreator --connectors [--workspace <file>]                 list them
       fasticreator --connectors add <name> [options]                 make one and show its secret once
       fasticreator --connectors secret|off|on|remove <connector>     new secret, disconnect, let in, delete

Options of add:
  --for <kind>       program (the default), agent, chatgpt, claude-web or service
  --level <level>    none, watch, suggest or edit
  --folder <folder>  where it may read and write files; can be repeated
  --export           it may export videos without asking
  --diagnostics      it may read the records of the black box
  --engineering      it may order captures and change how the editor computes (speed, memory, spare)
  --network          it may download the models of neural networks
  --read-settings    it may read the settings of the editor
  --change-settings  it may read and change them
  --change-shelves   it may change your presets, curves, title styles, templates and fonts
  --own-effects      it may bring code of its own effects
  --page <address>   a page that may connect from a browser, like http://localhost:5173; can be repeated
";

enum Asked {
    Help,
    List,
    Add(New),
    Change(DoorAction),
}

struct New {
    name: String,
    profile: Profile,
    level: Option<Level>,
    extras: Extras,
    folders: Vec<String>,
    pages: Vec<String>,
}

pub fn manage(args: &[String]) -> anyhow::Result<ExitCode> {
    let (asked, workspace) = match read(args) {
        Ok(asked) => asked,
        Err(why) => {
            eprintln!("{why}\n\n{USAGE}");
            return Ok(ExitCode::from(BAD_USAGE));
        }
    };
    let desk = Desk::open(store(workspace).folder())?;
    match asked {
        Asked::Help => print!("{USAGE}"),
        Asked::List => desk.list()?,
        Asked::Add(new) => desk.add(new)?,
        Asked::Change(action) => desk.change(action)?,
    }
    Ok(ExitCode::SUCCESS)
}

fn read(args: &[String]) -> Result<(Asked, Option<PathBuf>), String> {
    let mut workspace = None;
    let mut rest = Vec::new();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => return Ok((Asked::Help, None)),
            "--workspace" => workspace = Some(PathBuf::from(value(&mut args, arg)?)),
            _ => rest.push(arg.clone()),
        }
    }
    let mut rest = rest.iter();
    let asked = match rest.next().map(String::as_str) {
        None | Some("list") => Asked::List,
        Some("add") => Asked::Add(read_new(&mut rest)?),
        Some(what) => {
            let action = match what {
                "secret" => DoorAction::ReplaceSecret,
                "off" => DoorAction::Disconnect,
                "on" => DoorAction::LetIn,
                "remove" => DoorAction::Remove,
                _ => return Err(format!("Unknown command {what}.")),
            };
            let name = value(&mut rest, what)?;
            let connector = ConnectorId::new(name);
            Asked::Change(action(connector.map_err(|_| no_such(name))?))
        }
    };
    match rest.next() {
        Some(extra) => Err(format!("{extra} is not expected here.")),
        None => Ok((asked, workspace)),
    }
}

fn no_such(name: &str) -> String {
    format!("There is no connector “{name}”.")
}

fn read_new(args: &mut Iter<'_, String>) -> Result<New, String> {
    let mut new = New {
        name: value(args, "add")?.to_owned(),
        profile: Profile::LocalProgram,
        level: None,
        extras: Extras::default(),
        folders: Vec::new(),
        pages: Vec::new(),
    };
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--for" => new.profile = profile_named(value(args, arg)?)?,
            "--level" => new.level = Some(level_named(value(args, arg)?)?),
            "--folder" => new.folders.push(value(args, arg)?.to_owned()),
            "--page" => new.pages.push(value(args, arg)?.to_owned()),
            flag if new.extras.take(flag) => {}
            _ => return Err(format!("Unknown option {arg}.")),
        }
    }
    Ok(new)
}

fn profile_named(name: &str) -> Result<Profile, String> {
    let known = Profile::ALL
        .into_iter()
        .find(|profile| profile_word(*profile) == name);
    known.ok_or_else(|| {
        let words = Profile::ALL.map(profile_word).join(", ");
        format!("There is no kind “{name}”. Choose one of: {words}.")
    })
}

const fn profile_word(profile: Profile) -> &'static str {
    match profile {
        Profile::LocalProgram => "program",
        Profile::CodingAgent => "agent",
        Profile::ChatGpt => "chatgpt",
        Profile::ClaudeWeb => "claude-web",
        Profile::OwnService => "service",
    }
}

/// Та же дверь, что у окна, над пустым проектом и без каналов: правила у списка одни.
struct Desk(DoorDesk);

impl Desk {
    fn open(folder: Option<PathBuf>) -> anyhow::Result<Self> {
        let actions = ProjectActions::new(ProjectHome::default(), Arc::<Errands>::default());
        let empty = Opened::new(Project::new(ProjectSettings::default()));
        let limits = ClientSettings::default();
        let host = crate::session::start(
            empty,
            &limits,
            Default::default(),
            Arc::new(actions),
            // Служб у этой программы нет, и настройки им ни к чему.
            &EnginePorts::absent(Choices::of(|| WorkspaceSettings::default().of_works()))?,
            ProgramPorts::default(),
        )?;
        let desk = DoorDesk::closed(&host, folder.as_deref(), OwnerIs::Away);
        if let Some(problem) = desk.view().problem {
            anyhow::bail!(problem);
        }
        Ok(Self(desk))
    }

    fn list(&self) -> anyhow::Result<()> {
        let connectors = self.0.view().connectors;
        if connectors.is_empty() {
            println!("Nobody may connect. Make a connector: fasticreator --connectors add <name>");
        }
        for one in &connectors {
            println!("{}", line_of(one));
        }
        Ok(())
    }

    fn add(&self, new: New) -> anyhow::Result<()> {
        let (name, profile) = (new.name.clone(), new.profile);
        let DoorAnswer::Secret { connector, secret } =
            self.0.carry_out(DoorAction::Add { name, profile })?
        else {
            anyhow::bail!("the connector has no secret");
        };
        // Секрет ещё никто не видел: коннектор, который не удалось описать, убирают, а не оставляют полусделанным.
        if let Err(error) = self.describe(&connector, &new) {
            self.0.carry_out(DoorAction::Remove(connector))?;
            return Err(error);
        }
        println!("connector: {connector}");
        println!("secret: {}", secret.reveal());
        if let Some(note) = profile.proven().note() {
            eprintln!("{}: {note}. {}", profile.title(), profile.hint());
        }
        Ok(())
    }

    fn describe(&self, connector: &ConnectorId, new: &New) -> anyhow::Result<()> {
        let level = new.level.unwrap_or_else(|| new.profile.usual_level());
        let folders = new.folders.iter().map(|folder| {
            // Права сверяют по полному пути: относительный значил бы разное у разных запусков.
            let full = std::path::absolute(folder)?;
            Ok(full.display().to_string())
        });
        let folders = folders.collect::<std::io::Result<_>>()?;
        self.0.carry_out(DoorAction::SetGrants {
            connector: connector.clone(),
            grants: new.extras.grants(level, folders),
        })?;
        if !new.pages.is_empty() {
            self.0.carry_out(DoorAction::SetPages {
                connector: connector.clone(),
                pages: new.pages.clone(),
            })?;
        }
        Ok(())
    }

    fn change(&self, action: DoorAction) -> anyhow::Result<()> {
        if let DoorAnswer::Secret { secret, .. } = self.0.carry_out(action)? {
            println!("secret: {}", secret.reveal());
        }
        Ok(())
    }
}

pub(super) fn line_of(one: &ConnectorView) -> String {
    let connector = &one.connector;
    let level = one.access.as_ref().map(|access| level_word(access.level));
    // При роли ступени нет: свои выдачи — только то, что поверх неё.
    let rights = match &one.role {
        Some(role) => format!("role {role}"),
        None => level.unwrap_or("custom rights").to_owned(),
    };
    let mut words = vec![
        connector.id.to_string(),
        connector.name.clone(),
        profile_word(connector.profile).to_owned(),
        rights,
    ];
    if !connector.is_on {
        words.push("disconnected".to_owned());
    }
    words.extend(connector.pages.iter().cloned());
    words.join("  ")
}
