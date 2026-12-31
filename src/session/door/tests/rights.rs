//! Роли, отдельные подключения и коннекторы из прежней версии: через настоящую дверь и клиента из библиотеки.
use super::*;
use crate::session::door::{EngineeringAnswer, EngineeringLine, RightChoice, RoleId};
use kernel::Origin;
use protocol::{ClientRule, Grant};

impl Program {
    fn owner_does(&self, action: DoorAction) {
        assert_eq!(
            self.desk.carry_out(action.clone()),
            Ok(DoorAnswer::Done),
            "{action:?}"
        );
    }

    fn only_role(&self) -> RoleId {
        let roles = self.desk.view().roles;
        assert_eq!(roles.len(), 1, "{roles:?}");
        roles[0].role.id.clone()
    }

    /// Что выходит коннектору по праву и чья строка это решила.
    fn said(&self, id: &ConnectorId, right: Right) -> (Decision, Option<Origin>) {
        let rulings = self.seen(id).rulings;
        let own = rulings.iter().find(|own| own.right == right).unwrap();
        (own.decision, own.origin)
    }
}

fn missing(client: &Client, at: &str) -> Option<Right> {
    let refused = mark(client, at).unwrap_err();
    refused.refusal().expect("отказало ядро").missing_right
}

/// Одна роль на двух подключениях: урезали роль — у обоих сразу кончается; своё слово о коннекторе перекрывает роль.
#[test]
fn a_role_on_two_programs_is_changed_in_one_place() {
    let folder = TempDir::new("door-role");
    let mut program = Program::over(&folder);
    program.open(&folder);
    let first = program.add("Cutter", Level::Edit);
    let second = program.add("Second", Level::Watch);
    program.owner_does(DoorAction::MakeRole {
        name: "Colorist".to_owned(),
        from: first.0.clone(),
    });
    let role = program.only_role();
    program.owner_does(DoorAction::Wear {
        connector: second.0.clone(),
        role: Some(role.clone()),
    });
    assert_eq!(program.desk.view().roles[0].worn_by, ["Cutter", "Second"]);
    let clients = [&first, &second].map(|one| program.connect(one).unwrap());
    mark(&clients[0], "1s").unwrap();
    mark(&clients[1], "2s").unwrap();
    let by_role = Some(Origin::Role);
    let edit = Right::EditDirectly;
    assert_eq!(program.said(&second.0, edit), (Decision::Allow, by_role));

    program.owner_does(DoorAction::SetRoleRight {
        role: role.clone(),
        right: edit,
        choice: RightChoice::Deny,
    });
    for client in &clients {
        assert_eq!(missing(client, "3s"), Some(edit));
    }
    assert_eq!(program.said(&first.0, edit), (Decision::Deny, by_role));

    program.owner_does(DoorAction::SetRight {
        connector: second.0.clone(),
        right: edit,
        choice: RightChoice::Allow,
    });
    mark(&clients[1], "4s").unwrap();
    assert_eq!(missing(&clients[0], "5s"), Some(edit));
    assert_eq!(
        program.said(&second.0, edit),
        (Decision::Allow, Some(Origin::Own))
    );

    // Убрали роль — всё, что шло из неё, кончается; своё остаётся. Читать проект после этого нечем, и версию снимок состояния
    // больше не называет: правят по той, что программа знала.
    let known = clients[1].situation().unwrap().revision;
    program.owner_does(DoorAction::RemoveRole(role));
    assert!(program.desk.view().roles.is_empty());
    let edit = clients[1].edit(Place::root(VariantId(1)), known);
    edit.command("marker.add", json!({ "at": "6s" }))
        .send()
        .unwrap();
    assert_eq!(program.rights_in_the_core(&first.0), []);
    let own: Vec<Grant> = program.rights_in_the_core(&second.0);
    assert_eq!(own.len(), 1, "{own:?}");
}

/// Предел отданного, заданный роли, получают все, кто её носит.
#[test]
fn a_byte_limit_of_a_role_reaches_its_wearers() {
    let folder = TempDir::new("door-role-limit");
    let program = Program::over(&folder);
    let (id, _) = program.add("Looker", Level::Watch);
    program.owner_does(DoorAction::MakeRole {
        name: "Look".to_owned(),
        from: id.clone(),
    });
    program.owner_does(DoorAction::LimitRoleBytes {
        role: program.only_role(),
        right: Right::ReadFrames,
        most: Some(1000),
    });
    let grants = program.rights_in_the_core(&id);
    let frames = grants.iter().find(|own| own.right == Right::ReadFrames);
    assert_eq!(frames.unwrap().scope.most_bytes, Some(1000));
}

/// Выбранная роль заменяет прежние свои выдачи: иначе они перекрыли бы её, и человек этого не увидел бы.
#[test]
fn a_chosen_role_replaces_the_former_rights_of_the_program() {
    let folder = TempDir::new("door-wear");
    let program = Program::over(&folder);
    let looker = program.add("Looker", Level::Watch);
    let editor = program.add("Editor", Level::Edit);
    program.owner_does(DoorAction::MakeRole {
        name: "Look".to_owned(),
        from: looker.0.clone(),
    });
    program.owner_does(DoorAction::Wear {
        connector: editor.0.clone(),
        role: Some(program.only_role()),
    });
    let looks = program.rights_in_the_core(&looker.0);
    assert_eq!(program.rights_in_the_core(&editor.0), looks);
    // Второй раз под тем же именем роль не заводят: их не различить.
    let again = program.desk.carry_out(DoorAction::MakeRole {
        name: "Look".to_owned(),
        from: looker.0.clone(),
    });
    assert_eq!(again, Err(DoorError::Connectors(ConnectorsError::RoleName)));
}

/// Одно из двух подключений урезано: соседнее работает, новое получает тот же потолок, пока владелец не снимет.
#[test]
fn one_connection_is_limited_from_the_window_and_its_neighbour_works() {
    let folder = TempDir::new("door-client");
    let mut program = Program::over(&folder);
    program.open(&folder);
    let helper = program.add("Helper", Level::Edit);
    let [first, second] = [(); 2].map(|()| program.connect(&helper).unwrap());
    let edit = Right::EditDirectly;
    program.owner_does(DoorAction::SetClientRule {
        client: first.id(),
        right: edit,
        rule: ClientRule::Deny,
    });
    assert_eq!(missing(&first, "1s"), Some(edit));
    mark(&second, "2s").unwrap();
    let view = program.seen(&helper.0);
    let rules_of = |client: &Client| {
        let own = view
            .clients
            .iter()
            .find(|one| one.id == client.id())
            .unwrap();
        own.rules.len()
    };
    assert_eq!((rules_of(&first), rules_of(&second)), (1, 0));
    assert_eq!(view.newcomers.len(), 1);
    let third = program.connect(&helper).unwrap();
    assert_eq!(missing(&third, "3s"), Some(edit));
    program.owner_does(DoorAction::LiftNewcomers(helper.0.clone()));
    let fourth = program.connect(&helper).unwrap();
    mark(&fourth, "4s").unwrap();
    assert!(program.seen(&helper.0).newcomers.is_empty());
}

/// Запрещено коннектору, но разрешено этому подключению: действует, пока оно здесь.
#[test]
fn an_allowance_from_the_window_lasts_while_the_program_is_here() {
    let folder = TempDir::new("door-while");
    let mut program = Program::over(&folder);
    program.open(&folder);
    let helper = program.add("Helper", Level::Watch);
    let client = program.connect(&helper).unwrap();
    let edit = Right::EditDirectly;
    assert_eq!(missing(&client, "1s"), Some(edit));
    program.owner_does(DoorAction::SetClientRule {
        client: client.id(),
        right: edit,
        rule: ClientRule::AllowWhileHere,
    });
    mark(&client, "2s").unwrap();
    drop(client);
    let client = program.connect(&helper).unwrap();
    assert_eq!(missing(&client, "3s"), Some(edit));
}

/// Выданное по одному не превращает ступень в «свою»; прямой запрет того, чего ступень и так не даёт, — тоже.
#[test]
fn single_rights_on_top_of_a_step_keep_the_step() {
    let folder = TempDir::new("door-extra");
    let program = Program::over(&folder);
    let (id, _) = program.add("Helper", Level::Edit);
    let choose = |right, choice| {
        program.owner_does(DoorAction::SetRight {
            connector: id.clone(),
            right,
            choice,
        });
        program.seen(&id).access
    };
    let access = choose(Right::Engineering, RightChoice::Allow).unwrap();
    assert_eq!((access.level, access.extra.len()), (Level::Edit, 1));
    let access = choose(Right::Network, RightChoice::Deny).unwrap();
    assert_eq!(access.level, Level::Edit);
    assert_eq!(
        program.said(&id, Right::Network),
        (Decision::Deny, Some(Origin::Own))
    );
    // Запрет того, что ступень даёт, — уже своё.
    assert_eq!(choose(Right::EditDirectly, RightChoice::Deny), None);
}

/// Файлы без папки не разрешить: пустой список значил бы весь диск.
#[test]
fn files_are_not_allowed_without_a_folder() {
    let folder = TempDir::new("door-nofolder");
    let program = Program::over(&folder);
    let (id, _) = program.add("Helper", Level::Edit);
    let before = program.rights_in_the_core(&id);
    for choice in [RightChoice::Allow, RightChoice::Ask] {
        let refused = program.desk.carry_out(DoorAction::SetRight {
            connector: id.clone(),
            right: Right::ReadFiles,
            choice,
        });
        assert_eq!(
            refused,
            Err(DoorError::Connectors(ConnectorsError::NoFolder))
        );
    }
    assert_eq!(program.rights_in_the_core(&id), before);
}

/// Коннектор из прежней версии получает ровно то, что имел: инженерное право само не прибавляется, а о настройках,
/// которые без него больше не поменять, спрашивают один раз.
#[test]
fn a_program_of_the_former_version_keeps_what_it_had_and_is_asked_once() {
    let folder = TempDir::new("door-former");
    let (changer, looker, had) = {
        let program = Program::over(&folder);
        let changes = Access {
            settings: SettingsAccess::Change,
            ..Access::usual(Level::Edit)
        };
        let changer = program.add("Changer", Level::Edit).0;
        program.let_do(&changer, changes);
        let looker = program.add("Looker", Level::Watch).0;
        let had = program.rights_in_the_core(&changer);
        (changer, looker, had)
    };
    // Переписывают как было до ролей: та же запись с прежней версией.
    let file = settings_in(&folder).join(super::super::connectors::FILE_NAME);
    let written = std::fs::read_to_string(&file).unwrap();
    let former = written.replace("\"version\": 2", "\"version\": 1");
    assert_ne!(former, written);
    std::fs::write(&file, former).unwrap();

    let program = Program::over(&folder);
    let line = |id| program.seen(id).connector.engineering;
    assert_eq!(program.rights_in_the_core(&changer), had);
    assert_eq!(line(&changer), EngineeringLine::Undecided);
    assert_eq!(line(&looker), EngineeringLine::Settled);
    // Перемена, которая об инженерном праве не говорит, вопроса не снимает и переживает перезапуск.
    program.owner_does(DoorAction::Rename {
        connector: changer.clone(),
        name: "Tuner".to_owned(),
    });
    assert_eq!(line(&changer), EngineeringLine::Undecided);
    program.owner_does(DoorAction::SettleEngineering {
        connector: changer.clone(),
        answer: EngineeringAnswer::Allow,
    });
    assert_eq!(line(&changer), EngineeringLine::Settled);
    let now = program.rights_in_the_core(&changer);
    let added: Vec<Right> = now
        .iter()
        .filter(|grant| !had.contains(grant))
        .map(|grant| grant.right)
        .collect();
    assert_eq!(added, [Right::Engineering]);
    assert_eq!(
        Program::over(&folder).seen(&changer).connector.engineering,
        EngineeringLine::Settled
    );
}

/// «Оставить как есть» ничего не прибавляет и убирает строку насовсем.
#[test]
fn keeping_the_former_rights_adds_nothing() {
    let folder = TempDir::new("door-keep");
    let program = Program::over(&folder);
    let changes = Access {
        settings: SettingsAccess::Change,
        ..Access::usual(Level::Edit)
    };
    let id = program.add("Changer", Level::Edit).0;
    program.let_do(&id, changes);
    let had = program.rights_in_the_core(&id);
    let file = settings_in(&folder).join(super::super::connectors::FILE_NAME);
    let written = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, written.replace("\"version\": 2", "\"version\": 1")).unwrap();
    let program = Program::over(&folder);
    program.owner_does(DoorAction::SettleEngineering {
        connector: id.clone(),
        answer: EngineeringAnswer::KeepAsIs,
    });
    assert_eq!(program.rights_in_the_core(&id), had);
    assert_eq!(
        program.seen(&id).connector.engineering,
        EngineeringLine::Settled
    );
}
