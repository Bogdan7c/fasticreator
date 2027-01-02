//! Что просьба окна или командной строки делает со списком. Один код и для записи в файл, и для пробы в памяти, по которой
//! отнятое действует сразу (`admission.rs`).
use super::{
    DoorAction, DoorAnswer,
    access::Access,
    connectors::{Connectors, ConnectorsError},
};
use kernel::Host;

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

/// Правит список. Выдачи, названные просьбой, уже подписаны проектом; выдачи ступени подписывает `host` здесь: ступень
/// строят по записанному в этот миг.
pub(super) fn perform(
    list: &mut Connectors,
    action: &DoorAction,
    host: &Host,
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
        DoorAction::ChooseStep { connector, level } => {
            list.choose_step(connector, *level, |grants| host.signed(grants))?;
        }
        DoorAction::SetGrants { connector, grants } => {
            list.set_grants(connector, grants.clone())?;
        }
        DoorAction::AddFolder { connector, folder } => list.add_folder(connector, folder)?,
        DoorAction::RemoveFolder { connector, folder } => list.remove_folder(connector, folder)?,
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
        DoorAction::AddPage { connector, page } => list.add_page(connector, page)?,
        DoorAction::RemovePage { connector, page } => list.remove_page(connector, page)?,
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
