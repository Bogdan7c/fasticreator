//! Решения владельца об одном подключении: урезать его отдельно от соседей или разрешить, пока оно не отключится.
#![allow(clippy::unwrap_used)]
mod common;

use common::*;
use kernel::*;
use protocol::*;

fn export() -> Need {
    Need::new(Right::Export)
}

fn work() -> JobOrder {
    JobOrder::new("export.video", Priority::Background)
}

/// Два подключения одного коннектора, оба с правом на вывод и с начатой работой.
fn two_exporting(hub: &mut Hub) -> (Link, [Link; 2], [JobRun; 2]) {
    let owner = join_owner(hub, at(0));
    let first = join_guest(hub, "maker", vec![allow(Right::Export)], at(0));
    let second = join_again(hub, "maker", at(0));
    let runs = [first, second].map(|link| {
        let job = hub.order_job(link, &export(), work(), at(0)).unwrap();
        hub.start_job(job, at(0)).unwrap()
    });
    (owner, [first, second], runs)
}

fn refused(hub: &mut Hub, link: Link, need: &Need) -> String {
    code(hub.authorize(link, need, at(2))).1
}

#[test]
fn one_of_two_clients_is_limited_and_its_neighbour_is_not() {
    let mut hub = hub();
    let (owner, [first, second], runs) = two_exporting(&mut hub);
    listen(&mut hub, first, &[Topic::Clients], at(0));
    hub.set_client_rule(
        owner,
        first.client(),
        Right::Export,
        ClientRule::Deny,
        at(1),
    )
    .unwrap();
    assert_eq!(runs.each_ref().map(JobRun::should_stop), [true, false]);
    assert_eq!(refused(&mut hub, first, &export()), reasons::CLIENT_LIMITED);
    assert!(hub.authorize(second, &export(), at(2)).is_ok());
    // Урезанный узнаёт об этом сам, а владелец видит, чем именно он урезан.
    let told = EventBody::RightsChanged {
        of: first.client(),
        grants: Vec::new(),
    };
    assert!(bodies(&hear(&mut hub, first, at(2))).contains(&&told));
    let seen = hub.snapshot(owner, at(2)).unwrap().participants;
    let rules_of = |link: Link| {
        let participant = seen.iter().find(|one| one.id == link.client()).unwrap();
        (participant.rules.clone(), participant.grants.len())
    };
    let denied = RuledRight {
        right: Right::Export,
        rule: ClientRule::Deny,
    };
    assert_eq!(rules_of(first), (vec![denied], 0));
    assert_eq!(rules_of(second), (Vec::new(), 1));
}

/// Урезали до вопроса: начатое без спроса обрывается, а дальше спрашивают.
#[test]
fn a_client_told_to_ask_loses_what_it_started_without_asking() {
    let mut hub = hub();
    let (owner, [first, second], runs) = two_exporting(&mut hub);
    hub.set_client_rule(owner, first.client(), Right::Export, ClientRule::Ask, at(1))
        .unwrap();
    assert_eq!(runs.each_ref().map(JobRun::should_stop), [true, false]);
    let asked = hub.authorize(first, &export(), at(2));
    assert_eq!(code(asked).0, RefusalCode::NeedsConfirmation);
    assert!(hub.authorize(second, &export(), at(2)).is_ok());
}

/// Из-под урезания не выйти, подключившись заново: новые подключения коннектора получают тот же потолок, пока владелец
/// его не снимет. Соседей, уже подключённых, это не задевает.
#[test]
fn a_new_connection_does_not_escape_the_limit() {
    let mut hub = hub();
    let (owner, [first, second], _) = two_exporting(&mut hub);
    hub.set_client_rule(
        owner,
        first.client(),
        Right::Export,
        ClientRule::Deny,
        at(1),
    )
    .unwrap();
    hub.disconnect(first, at(1));
    let anew = join_again(&mut hub, "maker", at(2));
    assert_eq!(refused(&mut hub, anew, &export()), reasons::CLIENT_LIMITED);
    assert!(hub.authorize(second, &export(), at(2)).is_ok());
    let maker = connector("maker");
    let held = hub.newcomer_rules(owner, &maker).unwrap();
    assert_eq!(held.len(), 1);
    hub.lift_newcomers(owner, &maker, at(2)).unwrap();
    let later = join_again(&mut hub, "maker", at(2));
    assert!(hub.authorize(later, &export(), at(2)).is_ok());
    // Уже урезанные остаются урезанными.
    assert_eq!(refused(&mut hub, anew, &export()), reasons::CLIENT_LIMITED);
}

/// Потолок новых меняют только ужесточение и явное снятие: ослабив одно подключение, владелец не открыл этим следующие,
/// даже если другого урезанного уже нет.
#[test]
fn only_an_explicit_lift_opens_the_newcomers() {
    let mut hub = hub();
    let (owner, [first, second], _) = two_exporting(&mut hub);
    let maker = connector("maker");
    let decide = |hub: &mut Hub, link: Link, rule| {
        hub.set_client_rule(owner, link.client(), Right::Export, rule, at(1))
            .unwrap();
    };
    let held = |hub: &Hub| {
        let rules = hub.newcomer_rules(owner, &maker).unwrap();
        rules.first().map(|one| one.rule)
    };
    decide(&mut hub, first, ClientRule::Ask);
    decide(&mut hub, second, ClientRule::Deny);
    assert_eq!(held(&hub), Some(ClientRule::Deny));
    decide(&mut hub, second, ClientRule::AsConnector);
    assert_eq!(held(&hub), Some(ClientRule::Deny));
    decide(&mut hub, first, ClientRule::AllowWhileHere);
    decide(&mut hub, first, ClientRule::AsConnector);
    assert_eq!(held(&hub), Some(ClientRule::Deny));
    hub.lift_newcomers(owner, &maker, at(2)).unwrap();
    assert_eq!(held(&hub), None);
}

/// Вернувшийся на своё место не выходит из-под потолка, который появился, пока его не было.
#[test]
fn a_client_that_comes_back_is_under_the_limit_of_newcomers() {
    let mut hub = hub();
    let (owner, [first, second], _) = two_exporting(&mut hub);
    let session = hub.session().clone();
    hub.disconnect(second, at(1));
    hub.set_client_rule(
        owner,
        first.client(),
        Right::Export,
        ClientRule::Deny,
        at(1),
    )
    .unwrap();
    let returning = comes_back(arrival("maker", guest("maker")), &session, second.client());
    let back = hub.connect(returning, at(2)).unwrap();
    assert_eq!(back.welcomed, Welcomed::Back);
    assert_eq!(
        refused(&mut hub, back.link, &export()),
        reasons::CLIENT_LIMITED
    );
}

/// Разрешение «пока не отключится» открывает то, чего коннектору не давали, и кончается вместе со связью: начатое по
/// нему обрывается, вернувшийся тот же клиент его не получает.
#[test]
fn an_allowance_ends_with_the_connection() {
    let mut hub = hub();
    let owner = join_owner(&mut hub, at(0));
    let link = join_guest(
        &mut hub,
        "maker",
        vec![grant(Right::Export, Decision::Deny)],
        at(0),
    );
    assert_eq!(refused(&mut hub, link, &export()), reasons::DENIED);
    hub.set_client_rule(
        owner,
        link.client(),
        Right::Export,
        ClientRule::AllowWhileHere,
        at(1),
    )
    .unwrap();
    let verdict = hub.explain(link, &export(), at(1)).unwrap();
    assert_eq!(verdict.because, Because::AllowedWhileHere);
    let mut waits = work();
    waits.when_client_leaves = WhenClientLeaves::Finish;
    let job = hub.order_job(link, &export(), waits, at(1)).unwrap();
    let run = hub.start_job(job, at(1)).unwrap();
    assert!(!run.should_stop());
    let session = hub.session().clone();
    hub.disconnect(link, at(2));
    assert!(run.should_stop(), "работа держалась на разрешении");
    let returning = comes_back(arrival("maker", guest("maker")), &session, link.client());
    let back = hub.connect(returning, at(3)).unwrap();
    assert_eq!(back.welcomed, Welcomed::Back);
    assert_eq!(refused(&mut hub, back.link, &export()), reasons::DENIED);
}

/// Разрешение подключению не открывает чужую папку и весь диск: пределы выдачи остаются, а права на файлы без папок не
/// бывает.
#[test]
fn an_allowance_does_not_widen_places() {
    let mut hub = hub();
    let owner = join_owner(&mut hub, at(0));
    let variant_two = Grant {
        right: Right::EditDirectly,
        decision: Decision::Allow,
        scope: Scope {
            variants: vec![VariantId::MAIN],
            ..Scope::default()
        },
    };
    let link = join_guest(&mut hub, "maker", vec![variant_two], at(0));
    for right in [Right::ReadFiles, Right::WriteFiles, Right::EditDirectly] {
        hub.set_client_rule(
            owner,
            link.client(),
            right,
            ClientRule::AllowWhileHere,
            at(1),
        )
        .unwrap();
    }
    assert!(
        hub.authorize(link, &Need::new(Right::ReadFiles), at(2))
            .is_err()
    );
    let other = Need::new(Right::EditDirectly).in_variant(VariantId(5));
    assert_eq!(refused(&mut hub, link, &other), reasons::OTHER_VARIANT);
    let own = Need::new(Right::EditDirectly).in_variant(VariantId::MAIN);
    assert!(hub.authorize(link, &own, at(2)).is_ok());
}

/// Решает только владелец: ни себя, ни соседа клиент изменить не может, окно владельца не урезают, а ушедшему
/// «пока не отключится» не выдают.
#[test]
fn only_the_owner_rules_over_a_client() {
    let mut hub = hub();
    let owner = join_owner(&mut hub, at(0));
    let link = join_guest(&mut hub, "maker", vec![allow(Right::Export)], at(0));
    let rule = |hub: &mut Hub, by: Link, client: ClientId, rule| {
        hub.set_client_rule(by, client, Right::Network, rule, at(1))
    };
    let own = rule(&mut hub, link, link.client(), ClientRule::AllowWhileHere);
    assert_eq!(code(own).1, reasons::OWNER_ONLY);
    let window = rule(&mut hub, owner, owner.client(), ClientRule::Deny);
    assert_eq!(code(window).1, reasons::OWNER_ONLY);
    let nobody = rule(&mut hub, owner, ClientId(u64::MAX), ClientRule::Deny);
    assert_eq!(code(nobody).0, RefusalCode::NotFound);
    hub.disconnect(link, at(1));
    let gone = rule(&mut hub, owner, link.client(), ClientRule::AllowWhileHere);
    assert_eq!(code(gone).1, reasons::CONNECTION_CLOSED);
    assert!(hub.newcomer_rules(link, &connector("maker")).is_err());
}

/// Отключили насовсем — урезание для новых подключений остаётся.
#[test]
fn an_expelled_client_does_not_come_back_unlimited() {
    let mut hub = hub();
    let (owner, [first, _], _) = two_exporting(&mut hub);
    hub.set_client_rule(
        owner,
        first.client(),
        Right::Export,
        ClientRule::Deny,
        at(1),
    )
    .unwrap();
    hub.expel(owner, first.client(), at(1)).unwrap();
    hub.tick(at(700));
    let anew = join_again(&mut hub, "maker", at(700));
    let asked = hub.authorize(anew, &export(), at(700));
    assert_eq!(code(asked).1, reasons::CLIENT_LIMITED);
}

/// Вернувшийся по ключу возобновления попадает под потолок, поставленный без него, тем же отзывом, что и все: начатое им
/// обрывается.
#[test]
fn a_returning_client_is_stopped_by_the_limit_it_missed() {
    let mut hub = hub();
    let owner = join_owner(&mut hub, at(0));
    let first = join_guest(&mut hub, "maker", vec![allow(Right::Export)], at(0));
    let order = JobOrder {
        when_client_leaves: WhenClientLeaves::Finish,
        ..work()
    };
    let job = hub.order_job(first, &export(), order, at(0)).unwrap();
    let run = hub.start_job(job, at(0)).unwrap();
    let session = hub.session().clone();
    hub.disconnect(first, at(1));
    let second = join_again(&mut hub, "maker", at(1));
    let denied = ClientRule::Deny;
    hub.set_client_rule(owner, second.client(), Right::Export, denied, at(1))
        .unwrap();
    // Урезали соседа: ушедшего это настигает, только когда он вернётся.
    assert!(!run.should_stop());
    let back = comes_back(arrival("Maker", guest("maker")), &session, first.client());
    let back = hub.connect(back, at(2)).unwrap();
    assert_eq!(back.link.client(), first.client());
    assert!(run.should_stop());
    assert_eq!(
        refused(&mut hub, back.link, &export()),
        reasons::CLIENT_LIMITED
    );
}
