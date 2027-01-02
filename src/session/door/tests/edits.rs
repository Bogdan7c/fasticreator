//! Правки списка программ: что они не меняют незаметно — ни роль из своих прав, ни смена ступени, ни правка по устаревшему
//! снимку, ни испорченный руками файл.
use super::*;
use crate::session::door::{RightChoice, connectors::FILE_NAME};
use protocol::{Grant, Scope};

fn done(program: &Program, action: DoorAction) {
    assert_eq!(
        program.desk.carry_out(action.clone()),
        Ok(DoorAnswer::Done),
        "{action:?}"
    );
}

fn allow(right: Right, folders: &[&str]) -> Grant {
    Grant {
        right,
        decision: Decision::Allow,
        scope: Scope {
            folders: folders.iter().map(|folder| (*folder).to_owned()).collect(),
            ..Scope::default()
        },
    }
}

fn has(grants: &[Grant], right: Right) -> bool {
    grants
        .iter()
        .any(|own| own.right == right && own.decision != Decision::Deny)
}

/// Роль из своих прав — только другая их запись: чего она выразить не может, остаётся у самой программы.
#[test]
fn a_role_made_from_rights_leaves_them_as_they_were() {
    let folder = TempDir::new("door-make-role");
    let program = Program::over(&folder);
    let (helper, _) = program.add("Helper", Level::Edit);
    let [read, written] = ["read", "written"].map(|name| folder.file(name).display().to_string());
    let mut grants = Access::usual(Level::Edit).grants();
    grants.push(allow(Right::ReadFiles, &[&read]));
    grants.push(allow(Right::WriteFiles, &[&written]));
    let mut exports = allow(Right::Export, &[]);
    exports.scope.until = Some(4_000_000_000);
    grants.push(exports);
    let connector = helper.clone();
    done(&program, DoorAction::SetGrants { connector, grants });
    done(
        &program,
        DoorAction::SetRight {
            connector: helper.clone(),
            right: Right::Network,
            choice: RightChoice::Deny,
        },
    );
    // Порядок выдач следует за тем, где они записаны, а смысл от порядка разных прав не зависит.
    let in_the_core = || {
        let mut grants = program.rights_in_the_core(&helper);
        grants.sort_by_key(|grant| grant.right);
        grants
    };
    let before = in_the_core();
    let name = "Cutter".to_owned();
    let from = helper.clone();
    done(&program, DoorAction::MakeRole { name, from });
    assert_eq!(in_the_core(), before);
    let kept = program.seen(&helper).connector.grants;
    let kept: Vec<Right> = kept.iter().map(|grant| grant.right).collect();
    // Разные папки у двух прав, свой срок и запрет роль выразить не может.
    for right in [
        Right::ReadFiles,
        Right::WriteFiles,
        Right::Export,
        Right::Network,
    ] {
        assert!(kept.contains(&right), "{right:?}: {kept:?}");
    }
    assert!(!kept.contains(&Right::EditDirectly), "{kept:?}");
    let role = &program.desk.view().roles[0].role;
    assert!(has(&role.grants, Right::EditDirectly));
    assert!(!has(&role.grants, Right::Export) && !has(&role.grants, Right::ReadFiles));
}

/// Прямое «нет» переживает перезапись прав без выбора ступени: снимает его только новое слово о том же праве.
#[test]
fn a_rewrite_of_rights_keeps_the_explicit_no() {
    let folder = TempDir::new("door-keeps-no");
    let program = Program::over(&folder);
    let (helper, _) = program.add("Helper", Level::Edit);
    done(
        &program,
        DoorAction::SetRight {
            connector: helper.clone(),
            right: Right::ReadFrames,
            choice: RightChoice::Deny,
        },
    );
    // Файлы приходят не переключателем, а папками: выбор папки прежнего «нет» тоже не снимает.
    done(
        &program,
        DoorAction::SetRight {
            connector: helper.clone(),
            right: Right::ReadFiles,
            choice: RightChoice::Deny,
        },
    );
    let folders = vec![folder.path().display().to_string()];
    for level in [Level::Watch, Level::Edit] {
        let access = Access {
            folders: folders.clone(),
            ..Access::usual(level)
        };
        program.let_do(&helper, access);
        let kept = program.rights_in_the_core(&helper);
        assert!(!has(&kept, Right::ReadFrames), "{level:?}: {kept:?}");
        assert!(!has(&kept, Right::ReadFiles), "{level:?}: {kept:?}");
        assert!(has(&kept, Right::WriteFiles), "{level:?}: {kept:?}");
    }
}

/// Выбранная ступень заменяет всё прежнее, а срок программы не её: он остаётся и там, где выдач нет вовсе.
#[test]
fn a_chosen_step_replaces_the_rows_and_keeps_the_time() {
    let folder = TempDir::new("door-step");
    let program = Program::over(&folder);
    let (helper, _) = program.add("Helper", Level::Edit);
    let connector = helper.clone();
    let (right, choice) = (Right::ReadFrames, RightChoice::Deny);
    done(
        &program,
        DoorAction::SetRight {
            connector,
            right,
            choice,
        },
    );
    let until = Some(u64::from(u32::MAX));
    let connector = helper.clone();
    done(&program, DoorAction::SetUntil { connector, until });
    for level in [Level::NoAccess, Level::Suggest] {
        let connector = helper.clone();
        done(&program, DoorAction::ChooseStep { connector, level });
        let seen = program.seen(&helper);
        assert_eq!(seen.connector.until, until, "{level:?}");
        assert_eq!(seen.access.map(|own| own.level), Some(level));
    }
    assert!(has(&program.rights_in_the_core(&helper), Right::ReadFrames));
}

/// Список без папок — тоже ответ: выдача, назвавшая папку сама, без него не открывает ничего, и прочтённый файл этого
/// не меняет. Таких выдач человек не видит, поэтому их убирают при чтении: иначе следующая правка прав списала бы с них список.
#[test]
fn a_list_without_folders_opens_no_files() {
    let folder = TempDir::new("door-no-list");
    let id = {
        let program = Program::over(&folder);
        let (id, _) = program.add("Helper", Level::Edit);
        let access = Access {
            folders: vec![folder.path().display().to_string()],
            ..Access::usual(Level::Edit)
        };
        program.let_do(&id, access);
        assert!(has(&program.rights_in_the_core(&id), Right::WriteFiles));
        id
    };
    rewrite(&folder, |file| {
        let connector = file["connectors"][0].as_object_mut().unwrap();
        assert!(connector.remove("folders").is_some());
    });
    let program = Program::over(&folder);
    let seen = program.seen(&id);
    assert!(seen.connector.folders.is_empty());
    assert!(!has(&program.rights_in_the_core(&id), Right::WriteFiles));
    assert!(!has(&seen.connector.grants, Right::ReadFiles));
    assert!(!has(&seen.connector.grants, Right::WriteFiles));

    // Меняют только срок — так, как это составляет карточка.
    let until = Some(u64::from(u32::MAX));
    let access = Access {
        until,
        ..seen.access.unwrap()
    };
    program.let_do(&id, access);
    let after = program.rights_in_the_core(&id);
    assert!(!has(&after, Right::ReadFiles) && !has(&after, Right::WriteFiles));
    assert!(program.seen(&id).connector.folders.is_empty());
}

/// Добавленная папка открывает ступени файлы. Убранная не открывает ничего — и там, где файловых строк у программы нет, а список остался от прежней ступени.
#[test]
fn only_an_added_folder_opens_files_to_a_step() {
    let folder = TempDir::new("door-step-folder");
    let storage = TempDir::new("door-step-storage");
    let [first, second] = ["first", "second"].map(|name| {
        let named = folder.path().join(name);
        std::fs::create_dir(&named).unwrap();
        named.display().to_string()
    });
    let program = Program::over(&storage);
    let (id, _) = program.add("Helper", Level::Edit);
    let set = |folders: &[&String]| {
        let folders: Vec<String> = folders.iter().map(|folder| (*folder).clone()).collect();
        refolder(&program, &id, &folders);
    };
    let may_write = || has(&program.rights_in_the_core(&id), Right::WriteFiles);

    set(&[&first]);
    assert!(may_write());
    // Ступень, названная программно без папок, файловых строк не оставляет, а список программы не трогает.
    program.let_do(&id, Access::usual(Level::Edit));
    assert_eq!(
        program.seen(&id).connector.folders,
        std::slice::from_ref(&first)
    );
    assert!(!may_write());
    set(&[]);
    assert!(!may_write());

    set(&[&first, &second]);
    assert!(may_write());
    program.let_do(&id, Access::usual(Level::Edit));
    set(&[&second]);
    assert!(!may_write());

    // «No» чтению не уносит с собой запись: она уходит с последней папкой и с новой возвращается, а чтение — нет.
    set(&[&first, &second]);
    let (connector, right, choice) = (id.clone(), Right::ReadFiles, RightChoice::Deny);
    done(
        &program,
        DoorAction::SetRight {
            connector,
            right,
            choice,
        },
    );
    set(&[]);
    set(&[&first]);
    assert!(may_write());
    assert!(!has(&program.rights_in_the_core(&id), Right::ReadFiles));
}

/// Удалить роль — то же, что снять её: что под нею выключило удаление папки, не возвращается вместе с новой папкой.
#[test]
fn a_removed_role_forgets_what_taking_it_off_forgets() {
    for is_removed in [false, true] {
        let folder = TempDir::new("door-role-gone");
        let program = Program::over(&folder);
        let (model, _) = program.add("Model", Level::Watch);
        let (helper, _) = program.add("Helper", Level::Watch);
        let (name, from) = ("Look".to_owned(), model);
        done(&program, DoorAction::MakeRole { name, from });
        let role = program.desk.view().roles[0].role.id.clone();
        let connector = helper.clone();
        let worn = Some(role.clone());
        done(
            &program,
            DoorAction::Wear {
                connector,
                role: worn,
            },
        );
        let place = |name: &str| {
            let place = folder.file(name);
            std::fs::create_dir(&place).unwrap();
            refolder(&program, &helper, &[place.display().to_string()]);
        };
        place("shots");
        done(
            &program,
            DoorAction::SetRight {
                connector: helper.clone(),
                right: Right::WriteFiles,
                choice: RightChoice::Allow,
            },
        );
        assert!(has(&program.rights_in_the_core(&helper), Right::WriteFiles));
        refolder(&program, &helper, &[]);

        let connector = helper.clone();
        if is_removed {
            done(&program, DoorAction::RemoveRole(role));
        } else {
            done(
                &program,
                DoorAction::Wear {
                    connector,
                    role: None,
                },
            );
        }
        place("other");
        let rights = program.rights_in_the_core(&helper);
        assert!(
            !has(&rights, Right::WriteFiles),
            "роль удалена: {is_removed}"
        );
    }
}

/// Правка по снимку, который успел устареть, не проходит: иначе она вернула бы отозванное в другом редакторе.
#[test]
fn an_edit_of_a_stale_list_is_refused() {
    let folder = TempDir::new("door-stale");
    let program = Program::over(&folder);
    let (helper, _) = program.add("Helper", Level::Edit);
    let seen = program.desk.view().revision;
    let other = Program::over(&folder);
    let take = DoorAction::SetRight {
        connector: helper.clone(),
        right: Right::EditDirectly,
        choice: RightChoice::Deny,
    };
    done(&other, take);
    let give_back = DoorAction::SetRight {
        connector: helper.clone(),
        right: Right::EditDirectly,
        choice: RightChoice::Allow,
    };
    let refused = program.desk.carry_out_seen(give_back.clone(), Some(seen));
    let changed = DoorError::Connectors(ConnectorsError::ChangedElsewhere);
    assert_eq!(refused, Err(changed));
    assert!(!has(
        &program.rights_in_the_core(&helper),
        Right::EditDirectly
    ));
    // Взглянув заново, владелец вправе и вернуть.
    let seen = program.desk.view().revision;
    let answer = program.desk.carry_out_seen(give_back, Some(seen));
    assert_eq!(answer, Ok(DoorAnswer::Done));
    assert!(has(
        &program.rights_in_the_core(&helper),
        Right::EditDirectly
    ));
}

/// Меняет записанный список руками, как это сделал бы человек в редакторе файлов.
fn rewrite(folder: &TempDir, how: impl FnOnce(&mut serde_json::Value)) {
    let path = settings_in(folder).join(FILE_NAME);
    let mut file = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    how(&mut file);
    std::fs::write(&path, serde_json::to_vec(&file).unwrap()).unwrap();
}

/// Два коннектора под одним номером смешали бы права одного с секретом другого: такой список не читают.
#[test]
fn a_list_with_one_identifier_twice_is_not_read() {
    let folder = TempDir::new("door-twins");
    let program = Program::over(&folder);
    program.add("Helper", Level::Edit);
    rewrite(&folder, |file| {
        let twin = file["connectors"][0].clone();
        file["connectors"].as_array_mut().unwrap().push(twin);
    });
    let view = Program::over(&folder).desk.view();
    assert!(view.problem.is_some() && view.connectors.is_empty());
}

/// Файл, составленный руками, не открывает больше папок, чем названо у программы, а без папок не открывает ни одной.
#[test]
fn a_hand_made_list_opens_no_folder_the_program_does_not_have() {
    let folder = TempDir::new("door-foreign-folders");
    let program = Program::over(&folder);
    let (helper, _) = program.add("Helper", Level::Edit);
    let own = folder.file("own").display().to_string();
    let foreign = folder.file("foreign").display().to_string();
    rewrite(&folder, |file| {
        let connector = &mut file["connectors"][0];
        connector["folders"] = json!([own]);
        connector["role"] = json!("wide");
        file["roles"] = json!([{ "id": "wide", "name": "Wide", "grants": [
            allow(Right::ReadFiles, &[&foreign]),
        ] }]);
    });
    let program = Program::over(&folder);
    assert!(!has(&program.rights_in_the_core(&helper), Right::ReadFiles));
    rewrite(&folder, |file| {
        file["connectors"][0]["folders"] = json!([]);
        file["connectors"][0]["role"] = json!(null);
        let grants = file["connectors"][0]["grants"].as_array_mut().unwrap();
        grants.push(json!(allow(Right::ReadFiles, &[])));
    });
    let program = Program::over(&folder);
    assert!(!has(&program.rights_in_the_core(&helper), Right::ReadFiles));

    // Своя выдача на чужую папку поверх роли, дающей чтение: убрав выдачу, слово роли вместо неё не ставят.
    rewrite(&folder, |file| {
        let connector = &mut file["connectors"][0];
        connector["folders"] = json!([own]);
        connector["role"] = json!("wide");
        connector["grants"] = json!([allow(Right::ReadFiles, &[&foreign])]);
        file["roles"][0]["grants"] = json!([allow(Right::ReadFiles, &[])]);
    });
    let program = Program::over(&folder);
    assert!(!has(&program.rights_in_the_core(&helper), Right::ReadFiles));
}

/// Уборка трогает только свои временные файлы: чужая копия с похожим именем остаётся.
#[test]
fn only_its_own_drafts_are_cleared_away() {
    let folder = TempDir::new("door-drafts");
    let program = Program::over(&folder);
    program.add("Helper", Level::Edit);
    let beside = |tail: &str| settings_in(&folder).join(format!("{FILE_NAME}.{tail}"));
    let ours = beside("123.4.tmp");
    let theirs = ["backup.tmp", "123.tmp", "123.4.5.tmp"].map(beside);
    for path in theirs.iter().chain([&ours]) {
        std::fs::write(path, "x").unwrap();
    }
    program.add("Second", Level::Watch);
    assert!(!ours.exists());
    assert!(theirs.iter().all(|path| path.exists()));
}

/// Один щелчок, который называет два права, — одна просьба и одна запись: половиной она не сохраняется.
#[test]
fn a_click_that_names_two_rights_is_one_write() {
    let folder = TempDir::new("door-one-click");
    let program = Program::over(&folder);
    let (helper, _) = program.add("Helper", Level::Edit);
    let open = Access {
        settings: SettingsAccess::Change,
        ..Access::usual(Level::Edit)
    };
    program.let_do(&helper, open.clone());
    let closed = Access {
        settings: SettingsAccess::Closed,
        ..open.clone()
    };
    let record = program.seen(&helper).connector;
    let mut asked = closed.page_edits(Some(&open), &record);
    assert_eq!(asked.len(), 1, "{asked:?}");
    let former = program.desk.view().revision;
    done(&program, asked.remove(0));
    assert_eq!(program.desk.view().revision, former + 1);
    let rights = program.rights_in_the_core(&helper);
    assert!(!has(&rights, Right::ReadSettings) && !has(&rights, Right::ChangeSettings));
}

/// Щёлкнули и тут же закрыли: принятое дописывается без единого кадра.
#[test]
fn an_accepted_click_is_written_though_the_window_closes_at_once() {
    let folder = TempDir::new("door-click-close");
    let program = Program::over(&folder);
    let (helper, _) = program.add("Helper", Level::Edit);
    let _answer = program
        .desk
        .ask(DoorAction::Disconnect(helper.clone()), None);
    drop(program);
    let program = Program::over(&folder);
    assert!(!program.seen(&helper).connector.is_on);
}

/// Карточка называет, сколько прав выдано сверх ступени. Считают все, какой бы строкой их ни дали: о незамеченном праве человек не вспомнит.
#[test]
fn every_right_beyond_the_step_is_counted() {
    assert_eq!(Access::usual(Level::Edit).beyond_the_step(), 0);
    let given = Access {
        // Чтение и запись файлов.
        folders: vec!["/films".to_owned()],
        // Вывод видео без вопроса.
        export: Decision::Allow,
        // Видеть и менять настройки.
        settings: SettingsAccess::Change,
        // Личные полки и свои эффекты.
        shelves: Allowed::Yes,
        own_effects: Allowed::Yes,
        ..Access::usual(Level::Edit)
    };
    assert_eq!(given.beyond_the_step(), 7);
}
