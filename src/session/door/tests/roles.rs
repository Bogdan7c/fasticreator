//! Границы роли: что у программы остаётся своим, когда она носит роль, и что в файле не принимают наугад.
use super::*;
use crate::session::door::{EngineeringLine, RightChoice, RoleId, connectors::FILE_NAME};
use protocol::{Grant, Scope};
use std::time::{SystemTime, UNIX_EPOCH};

fn done(program: &Program, action: DoorAction) {
    assert_eq!(
        program.desk.carry_out(action.clone()),
        Ok(DoorAnswer::Done),
        "{action:?}"
    );
}

fn role_of(program: &Program, name: &str) -> RoleId {
    let roles = program.desk.view().roles;
    let found = roles.into_iter().find(|own| own.role.name == name);
    found.expect("такая роль заведена").role.id
}

fn in_an_hour() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    now.as_secs() + 3600
}

fn of(grants: &[Grant], right: Right) -> Vec<&Grant> {
    grants.iter().filter(|own| own.right == right).collect()
}

/// Своё слово о праве заменяет слово роли целиком, вместе с пределом: иначе после своих байт шли бы ролевые без счёта.
#[test]
fn the_programs_own_word_on_a_right_replaces_the_roles_word_with_its_limits() {
    let folder = TempDir::new("door-own-word");
    let program = Program::over(&folder);
    let (looker, _) = program.add("Looker", Level::Watch);
    let name = "Look".to_owned();
    done(
        &program,
        DoorAction::MakeRole {
            name,
            from: looker.clone(),
        },
    );
    let (second, _) = program.add("Second", Level::Watch);
    let role = Some(role_of(&program, "Look"));
    done(
        &program,
        DoorAction::Wear {
            connector: second.clone(),
            role,
        },
    );
    let right = Right::ReadFrames;
    let connector = second.clone();
    let choice = RightChoice::Ask;
    done(
        &program,
        DoorAction::SetRight {
            connector,
            right,
            choice,
        },
    );
    let connector = second.clone();
    let most = Some(1000);
    done(
        &program,
        DoorAction::LimitBytes {
            connector,
            right,
            most,
        },
    );
    let grants = program.rights_in_the_core(&second);
    let frames = of(&grants, right);
    assert_eq!(
        frames.len(),
        1,
        "за своей выдачей осталась ролевая: {frames:?}"
    );
    assert_eq!(frames[0].scope.most_bytes, Some(1000));
}

/// Надели роль — срок, папки и свои «No» остаются у программы, прочие свои ответы уходят.
#[test]
fn a_worn_role_keeps_the_term_the_folders_and_the_noes_of_the_program() {
    let folder = TempDir::new("door-bounds");
    let program = Program::over(&folder);
    let (editor, _) = program.add("Editor", Level::Edit);
    let home = folder.path().display().to_string();
    let with_files = Access {
        folders: vec![home.clone()],
        ..Access::usual(Level::Edit)
    };
    program.let_do(&editor, with_files);
    let name = "Files".to_owned();
    done(&program, DoorAction::MakeRole { name, from: editor });
    // Роль не несёт ни срока, ни папок того, с кого списана.
    let role = program.desk.view().roles[0].role.clone();
    let has_bounds = |own: &Grant| own.scope.until.is_some() || !own.scope.folders.is_empty();
    assert!(!role.grants.iter().any(has_bounds), "{:?}", role.grants);

    let until = in_an_hour();
    let (timed, _) = program.add("Timed", Level::Edit);
    let own_home = folder.file("own");
    std::fs::create_dir(&own_home).unwrap();
    let own_home = own_home.display().to_string();
    let access = Access {
        folders: vec![own_home.clone()],
        until: Some(until),
        ..Access::usual(Level::Edit)
    };
    program.let_do(&timed, access);
    let connector = timed.clone();
    let right = Right::Merge;
    let choice = RightChoice::Deny;
    done(
        &program,
        DoorAction::SetRight {
            connector,
            right,
            choice,
        },
    );
    let worn = Some(role_of(&program, "Files"));
    done(
        &program,
        DoorAction::Wear {
            connector: timed.clone(),
            role: worn,
        },
    );

    let grants = program.rights_in_the_core(&timed);
    let denied: Vec<_> = of(&grants, Right::Merge);
    assert_eq!(denied.len(), 1, "{denied:?}");
    assert_eq!(denied[0].decision, Decision::Deny);
    for grant in grants.iter().filter(|own| own.decision != Decision::Deny) {
        assert_eq!(grant.scope.until, Some(until), "{grant:?}");
    }
    let files = of(&grants, Right::ReadFiles);
    assert_eq!(files.len(), 1, "{grants:?}");
    assert_eq!(files[0].scope.folders, [own_home]);
    // Свои «да» ушли: у коннектора остались только запреты.
    let kept = program.seen(&timed).connector.grants;
    assert!(
        kept.iter().all(|own| own.decision == Decision::Deny),
        "{kept:?}"
    );

    // Без папки право на файлы из роли не действует вовсе: пустой список значил бы весь диск.
    let (bare, _) = program.add("Bare", Level::Watch);
    let worn = Some(role_of(&program, "Files"));
    done(
        &program,
        DoorAction::Wear {
            connector: bare.clone(),
            role: worn,
        },
    );
    let grants = program.rights_in_the_core(&bare);
    assert_eq!(of(&grants, Right::ReadFiles), Vec::<&Grant>::new());
    assert_eq!(of(&grants, Right::WriteFiles), Vec::<&Grant>::new());
}

/// Убрали у программы последнюю папку — файлов у неё не остаётся ни по своей выдаче, ни по роли: пустой список не должен
/// стать всем диском.
#[test]
fn a_program_left_without_folders_has_no_files_at_all() {
    let folder = TempDir::new("door-last-folder");
    let program = Program::over(&folder);
    let (id, _) = program.add("Helper", Level::Edit);
    let access = Access {
        folders: vec![folder.path().display().to_string()],
        ..Access::usual(Level::Edit)
    };
    program.let_do(&id, access);
    let name = "Files".to_owned();
    let from = id.clone();
    done(&program, DoorAction::MakeRole { name, from });
    let connector = id.clone();
    let right = Right::ReadFiles;
    let choice = RightChoice::Allow;
    done(
        &program,
        DoorAction::SetRight {
            connector,
            right,
            choice,
        },
    );
    let connector = id.clone();
    let folders = Vec::new();
    done(&program, DoorAction::SetFolders { connector, folders });
    // Остаться может только запрет: разрешать или спрашивать о файлах больше нечего.
    let grants = program.rights_in_the_core(&id);
    let open = |right| {
        of(&grants, right)
            .into_iter()
            .find(|own| own.decision != protocol::Decision::Deny)
    };
    assert_eq!(open(Right::ReadFiles), None);
    assert_eq!(open(Right::WriteFiles), None);
}

/// Список из нескольких строк об одном праве, составленный руками, переключатель не сводит к первой: «No» запрещает всё,
/// а «Ask» и «Yes» меняют ответ в разрешающих строках и оставляют их пределы и исключения.
#[test]
fn a_hand_made_list_of_one_right_is_not_folded_into_its_first_line() {
    let folder = TempDir::new("door-lines");
    let program = Program::over(&folder);
    let (id, _) = program.add("Helper", Level::Watch);
    let line = |decision, most_bytes| Grant {
        right: Right::ReadSound,
        decision,
        scope: Scope {
            most_bytes,
            ..Scope::default()
        },
    };
    let variants = vec![VariantId(7)];
    let mut except = line(Decision::Deny, None);
    except.scope.variants = variants;
    let grants = vec![except, line(Decision::Allow, Some(10))];
    let connector = id.clone();
    done(&program, DoorAction::SetGrants { connector, grants });
    let choose = |choice| {
        let connector = id.clone();
        let right = Right::ReadSound;
        done(
            &program,
            DoorAction::SetRight {
                connector,
                right,
                choice,
            },
        );
        let grants = program.seen(&id).connector.grants;
        let told = grants
            .iter()
            .map(|own| (own.decision, own.scope.most_bytes));
        told.collect::<Vec<_>>()
    };
    let asked = [(Decision::Deny, None), (Decision::Ask, Some(10))];
    assert_eq!(choose(RightChoice::Ask), asked);
    let allowed = [(Decision::Deny, None), (Decision::Allow, Some(10))];
    assert_eq!(choose(RightChoice::Allow), allowed);
    assert_eq!(choose(RightChoice::Deny), [(Decision::Deny, None)]);
}

/// Две роли под одним именем человек не различил бы, а под одним номером не различила бы программа: регистр тут не в счёт,
/// и файл с такими не читают.
#[test]
fn two_roles_of_one_name_or_number_are_not_taken() {
    let folder = TempDir::new("door-twins");
    let program = Program::over(&folder);
    let (id, _) = program.add("Helper", Level::Watch);
    let name = "Colorist".to_owned();
    done(
        &program,
        DoorAction::MakeRole {
            name,
            from: id.clone(),
        },
    );
    let again = program.desk.carry_out(DoorAction::MakeRole {
        name: "colorist".to_owned(),
        from: id,
    });
    assert_eq!(again, Err(DoorError::Connectors(ConnectorsError::RoleName)));

    let file = settings_in(&folder).join(FILE_NAME);
    let written = std::fs::read(&file).unwrap();
    for (what, renamed) in [("name", "COLORIST"), ("id", "Another")] {
        let mut twins: serde_json::Value = serde_json::from_slice(&written).unwrap();
        let mut twin = twins["roles"][0].clone();
        twin["name"] = json!(renamed);
        if what == "name" {
            twin["id"] = json!("another-role");
        }
        twins["roles"].as_array_mut().unwrap().push(twin);
        std::fs::write(&file, serde_json::to_vec(&twins).unwrap()).unwrap();
        let view = Program::over(&folder).desk.view();
        assert_eq!(view.connectors.len(), 0, "{what}");
        assert!(view.problem.is_some(), "{what}");
    }
}

/// Прежней программе, читавшей нутро редактора, заказ съёмки без инженерного права тоже закрыт, и её об этом спрашивают.
#[test]
fn a_former_program_that_read_deep_inside_is_asked_about_engineering() {
    let folder = TempDir::new("door-former-deep");
    let id = {
        let program = Program::over(&folder);
        let (id, _) = program.add("Prober", Level::Watch);
        let access = Access::usual(Level::Watch);
        let grants = access.grants_with([Right::ReadDeep]);
        let connector = id.clone();
        done(&program, DoorAction::SetGrants { connector, grants });
        id
    };
    let file = settings_in(&folder).join(FILE_NAME);
    let written = std::fs::read_to_string(&file).unwrap();
    let former = written.replace("\"version\": 2", "\"version\": 1");
    std::fs::write(&file, former).unwrap();
    let program = Program::over(&folder);
    let line = program.seen(&id).connector.engineering;
    assert_eq!(line, EngineeringLine::Undecided);
}

/// Недописанный список, оставшийся от оборванной записи, не лежит рядом с настоящим вечно.
#[test]
fn a_leftover_of_a_broken_write_is_removed_by_the_next_one() {
    let folder = TempDir::new("door-leftover");
    let program = Program::over(&folder);
    program.add("Helper", Level::Watch);
    let leftover = settings_in(&folder).join(format!("{FILE_NAME}.1.0.tmp"));
    std::fs::write(&leftover, b"{").unwrap();
    program.add("Second", Level::Watch);
    assert!(!leftover.exists());
}
