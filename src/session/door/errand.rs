//! Что просьба окна или командной строки делает со списком. Один код и для записи в файл, и для пробы в памяти, по которой
//! отнятое действует сразу (`admission.rs`).
use super::{
    DoorAction, DoorAnswer,
    access::Access,
    connectors::{Connectors, ConnectorsError},
};

/// Правит ли просьба список. Остальные говорят с ядром и дверью и диска не касаются.
pub(super) fn is_of_the_list(action: &DoorAction) -> bool {
    !matches!(
        action,
        DoorAction::SetClientRule { .. }
            | DoorAction::LiftNewcomers(_)
            | DoorAction::Expel(_)
            | DoorAction::Answer { .. }
            | DoorAction::ForgetTurnedAway
    )
}

/// Правит список. Выдачи в просьбе уже подписаны проектом.
pub(super) fn perform(
    list: &mut Connectors,
    action: &DoorAction,
) -> Result<DoorAnswer, ConnectorsError> {
    match action {
        DoorAction::Add { name, profile } => {
            let grants = Access::usual(profile.usual_level()).grants();
            let (connector, secret) = list.add(name, *profile, grants)?;
            return Ok(DoorAnswer::Secret { connector, secret });
        }
        DoorAction::ReplaceSecret(connector) => {
            let secret = list.replace_secret(connector)?;
            let connector = connector.clone();
            return Ok(DoorAnswer::Secret { connector, secret });
        }
        DoorAction::Rename { connector, name } => list.rename(connector, name)?,
        DoorAction::ChooseStep { connector, grants } => {
            list.choose_step(connector, grants.clone())?;
        }
        DoorAction::SetGrants { connector, grants } => {
            list.set_grants(connector, grants.clone())?;
        }
        DoorAction::SetFolders { connector, folders } => {
            list.set_folders(connector, folders.clone())?;
        }
        DoorAction::SetUntil { connector, until } => list.set_until(connector, *until)?,
        DoorAction::SetRight {
            connector,
            right,
            choice,
        } => list.choose_right(connector, *right, *choice)?,
        DoorAction::SetRights { connector, choices } => list.choose_rights(connector, choices)?,
        DoorAction::LimitBytes {
            connector,
            right,
            most,
        } => list.limit_bytes(connector, *right, *most)?,
        DoorAction::SettleEngineering { connector, answer } => {
            list.settle_engineering(connector, *answer)?;
        }
        DoorAction::Wear { connector, role } => list.wear(connector, role.clone())?,
        DoorAction::MakeRole { name, from } => {
            list.make_role(name, from)?;
        }
        DoorAction::RenameRole { role, name } => list.rename_role(role, name)?,
        DoorAction::LimitRoleBytes { role, right, most } => {
            list.limit_role_bytes(role, *right, *most)?;
        }
        DoorAction::SetRoleRight {
            role,
            right,
            choice,
        } => list.choose_role_right(role, *right, *choice)?,
        DoorAction::RemoveRole(role) => list.remove_role(role)?,
        DoorAction::SetPages { connector, pages } => list.set_pages(connector, pages)?,
        DoorAction::Disconnect(connector) => list.edit(connector, |one| one.is_on = false)?,
        DoorAction::LetIn(connector) => list.edit(connector, |one| one.is_on = true)?,
        DoorAction::Remove(connector) => list.remove(connector)?,
        DoorAction::SetClientRule { .. }
        | DoorAction::LiftNewcomers(_)
        | DoorAction::Expel(_)
        | DoorAction::Answer { .. }
        | DoorAction::ForgetTurnedAway => {}
    }
    Ok(DoorAnswer::Done)
}
