//! Права: кому что можно, где именно и что делать, когда владелец просил спрашивать.
#![allow(clippy::unwrap_used)]
mod common;

use common::*;
use kernel::*;
use protocol::*;
use std::time::Duration;

fn scoped(right: Right, decision: Decision, scope: Scope) -> Grant {
    Grant {
        right,
        decision,
        scope,
    }
}

fn in_variants(variants: &[u64]) -> Scope {
    Scope {
        variants: variants.iter().copied().map(VariantId).collect(),
        project: Some(project()),
        ..Scope::default()
    }
}

fn why(hub: &mut Hub, link: Link, need: &Need, now: Now) -> (Decision, Because, Option<usize>) {
    let verdict = hub.explain(link, need, now).unwrap();
    (verdict.decision, verdict.because, verdict.grant)
}

#[test]
fn the_first_matching_grant_decides_and_says_why() {
    let mut hub = hub();
    let grants = vec![
        scoped(Right::EditDirectly, Decision::Deny, in_variants(&[1])),
        scoped(Right::EditDirectly, Decision::Ask, in_variants(&[2])),
        scoped(Right::EditDirectly, Decision::Allow, Scope::default()),
        scoped(Right::ReadFrames, Decision::Allow, in_variants(&[3])),
    ];
    let link = join_guest(&mut hub, "editor", grants, at(0));
    let edit = |variant| Need::new(Right::EditDirectly).in_variant(VariantId(variant));
    let mut ask = |need: &Need| why(&mut hub, link, need, at(0));
    assert_eq!(ask(&edit(1)), (Decision::Deny, Because::Denied, Some(0)));
    assert_eq!(ask(&edit(2)), (Decision::Ask, Because::MustAsk, Some(1)));
    assert_eq!(ask(&edit(3)), (Decision::Allow, Because::Granted, Some(2)));
    // Вариант не назван: вдруг он запретный.
    let nowhere = Need::new(Right::EditDirectly);
    assert_eq!(ask(&nowhere), (Decision::Deny, Because::Denied, Some(0)));
    let frames = Need::new(Right::ReadFrames);
    assert_eq!(ask(&frames), (Decision::Deny, Because::PlaceNotNamed, None));
    let frames = frames.in_variant(VariantId(4));
    assert_eq!(ask(&frames), (Decision::Deny, Because::OtherVariant, None));
    let absent = Need::new(Right::Microphone);
    assert_eq!(ask(&absent), (Decision::Deny, Because::NotGranted, None));
}

#[test]
fn a_client_cannot_widen_its_own_rights() {
    let mut hub = hub();
    let owner = join_owner(&mut hub, at(0));
    // Даже с правом менять настройки.
    let settings = vec![
        allow(Right::ChangeSettings),
        grant(Right::Export, Decision::Ask),
    ];
    let link = join_guest(&mut hub, "sly", settings, at(0));
    let everything = Rights::everything();
    let owner_only = (RefusalCode::Forbidden, reasons::OWNER_ONLY.to_owned());
    let attempt = hub.set_rights(link, &connector("sly"), everything, at(0));
    assert_eq!(code(attempt), owner_only);
    let export = Need::new(Right::Export);
    let asked = hub.authorize(link, &export, at(0)).unwrap_err();
    let question = QuestionId(asked.details["question"].as_u64().unwrap());
    let attempt = hub.answer(link, question, Answer::Once, at(0));
    assert_eq!(code(attempt), owner_only);
    assert_eq!(code(hub.questions(link, at(0))), owner_only);
    assert!(hub.answer(owner, question, Answer::No, at(0)).is_ok());
}

#[test]
fn an_expired_right_is_gone_even_before_anyone_cleans_up() {
    let mut hub = hub();
    let until = Scope {
        until: Some(START + 10),
        ..Scope::default()
    };
    let grants = vec![
        scoped(Right::ReadFrames, Decision::Allow, until),
        allow(Right::ReadProject),
    ];
    let link = join_guest(&mut hub, "viewer", grants, at(0));
    listen(&mut hub, link, &[Topic::Clients], at(0));
    let frames = Need::new(Right::ReadFrames);
    let lease = hub
        .lend(link, &frames, picture(1, Duration::from_secs(5)), at(8))
        .unwrap();
    assert_eq!(hub.next_deadline(), Some(Duration::from_secs(10)));
    assert!(hub.lease(link, lease.id, at(9)).is_ok());
    let expired = (RefusalCode::Forbidden, reasons::EXPIRED.to_owned());
    // Вышедший срок отнимает аренду так же, как отобранное право: её больше нет.
    let over = (RefusalCode::NotFound, reasons::LEASE_OVER.to_owned());
    assert_eq!(code(hub.lease(link, lease.id, at(10))), over);
    assert_eq!(code(hub.authorize(link, &frames, at(10))), expired);
    // Соседний поток спросил часы раньше, а пришёл позже: право от этого не оживает.
    assert_eq!(code(hub.authorize(link, &frames, at(3))), expired);

    hub.tick(at(10));
    assert_eq!(hub.take_cleanup().resources, [lease.id]);
    let heard = hear(&mut hub, link, at(10));
    let told = EventBody::RightsChanged {
        of: link.client(),
        grants: vec![allow(Right::ReadProject)],
    };
    assert!(bodies(&heard).contains(&&told));
}

/// Предел байт считается на коннектор: ни обрыв, ни новое подключение счёт не обнуляют.
#[test]
fn spent_bytes_stay_spent() {
    let mut hub = hub();
    let owner = join_owner(&mut hub, at(0));
    let capped = || {
        let scope = Scope {
            most_bytes: Some(100),
            ..Scope::default()
        };
        vec![scoped(Right::ReadSound, Decision::Allow, scope)]
    };
    let sound = Need::new(Right::ReadSound);
    let link = join_guest(&mut hub, "listener", capped(), at(0));
    let take = |hub: &mut Hub, link, bytes, now| {
        let offer = picture(bytes, Duration::from_secs(1));
        hub.lend(link, &sound, offer, now).map(|lease| lease.id)
    };
    let spent = (RefusalCode::Forbidden, reasons::BYTES_SPENT.to_owned());
    let first = take(&mut hub, link, 60, at(0)).unwrap();
    assert_eq!(code(take(&mut hub, link, 41, at(0))), spent);
    // Возврат аренды байт не возвращает: клиент их уже прочитал.
    hub.release(link, first, at(0)).unwrap();
    assert_eq!(code(take(&mut hub, link, 41, at(0))), spent);
    hub.disconnect(link, at(1));
    let again = join_again(&mut hub, "listener", at(1));
    assert_ne!(again.client(), link.client());
    assert_eq!(code(take(&mut hub, again, 41, at(1))), spent);
    // Перевыдача того же права — тоже не новый счёт.
    hub.set_rights(owner, &connector("listener"), rights(capped()), at(1))
        .unwrap();
    assert_eq!(code(take(&mut hub, again, 41, at(1))), spent);
    assert!(take(&mut hub, again, 40, at(1)).is_ok());
}

struct Asked {
    hub: Hub,
    owner: Link,
    client: Link,
    need: Need,
}

fn somebody_asks() -> Asked {
    let mut hub = hub();
    let owner = join_owner(&mut hub, at(0));
    listen(&mut hub, owner, &[Topic::Clients], at(0));
    let grants = vec![grant(Right::Merge, Decision::Ask)];
    let client = join_guest(&mut hub, "asker", grants, at(0));
    // О судьбе своего вопроса узнаёт и тот, кто на вести о клиентах не подписан.
    listen(&mut hub, client, &[Topic::Document], at(0));
    let need = Need::new(Right::Merge).in_variant(VariantId(1));
    Asked {
        hub,
        owner,
        client,
        need,
    }
}

fn question_in(refusal: &Refusal) -> QuestionId {
    assert_eq!(refusal.code, RefusalCode::NeedsConfirmation);
    assert!(refusal.may_retry());
    QuestionId(refusal.details["question"].as_u64().unwrap())
}

#[test]
fn the_owner_answers_a_question_once() {
    let Asked {
        mut hub,
        owner,
        client,
        need,
    } = somebody_asks();
    let first = hub.authorize(client, &need, at(1)).unwrap_err();
    let question = question_in(&first);
    // Нетерпеливый повтор второго вопроса не заводит.
    let again = hub.authorize(client, &need, at(2)).unwrap_err();
    assert_eq!(question_in(&again), question);
    let asked = hub.questions(owner, at(2)).unwrap();
    assert_eq!(asked.len(), 1);
    assert_eq!(
        (asked[0].client, asked[0].right, asked[0].variant),
        (client.client(), Right::Merge, Some(VariantId(1)))
    );

    /// Окно, где владелец уже нажал «разрешить один раз».
    struct Window;
    impl OwnerDecisions for Window {
        fn answer(&self, question: &Question) -> Option<Answer> {
            (question.right == Right::Merge).then_some(Answer::Once)
        }
    }
    for (question, answer) in consult(&Window, &asked) {
        hub.answer(owner, question, answer, at(3)).unwrap();
    }
    let heard = hear(&mut hub, client, at(3));
    let answered = EventBody::Answered {
        question,
        to: client.client(),
        decision: Decision::Allow,
        expires_in_ms: Some(20_000),
    };
    assert_eq!(bodies(&heard).last(), Some(&&answered));

    // Разрешили слить первый вариант, а не что попало.
    let other = Need::new(Right::Merge).in_variant(VariantId(2));
    let elsewhere = hub.authorize(client, &other, at(4)).unwrap_err();
    assert_ne!(question_in(&elsewhere), question);
    let permit = hub.authorize(client, &need, at(4)).unwrap();
    assert_eq!(hub.confirm(&permit, at(5)), Ok(()));
    let third = hub.authorize(client, &need, at(5)).unwrap_err();
    assert_ne!(question_in(&third), question, "один раз — это один раз");
    // Запрет сильнее прежнего «да».
    let nothing = Rights::default();
    hub.set_rights(owner, &connector("asker"), nothing, at(6))
        .unwrap();
    assert!(hub.confirm(&permit, at(6)).is_err());
}

#[test]
fn no_and_silence_are_both_refusals() {
    let Asked {
        mut hub,
        owner,
        client,
        need,
    } = somebody_asks();
    let question = question_in(&hub.authorize(client, &need, at(0)).unwrap_err());
    hub.answer(owner, question, Answer::No, at(1)).unwrap();
    let said_no = (RefusalCode::Forbidden, reasons::OWNER_SAID_NO.to_owned());
    assert_eq!(code(hub.authorize(client, &need, at(2))), said_no);
    assert_eq!(code(hub.authorize(client, &need, at(20))), said_no);

    // Через время спросить можно снова. На этот раз владелец не ответил.
    let question = question_in(&hub.authorize(client, &need, at(21)).unwrap_err());
    hub.tick(at(21));
    assert_eq!(hub.next_deadline(), Some(Duration::from_secs(51)));
    hub.tick(at(51));
    let heard = hear(&mut hub, client, at(51));
    let silent = EventBody::Answered {
        question,
        to: client.client(),
        decision: Decision::Deny,
        expires_in_ms: None,
    };
    assert_eq!(bodies(&heard).last(), Some(&&silent));
    let late = hub.answer(owner, question, Answer::Once, at(52));
    assert_eq!(code(late).0, RefusalCode::NotFound);
    assert!(hub.authorize(client, &need, at(52)).is_err());
}

#[test]
fn a_lasting_yes_lasts_as_long_as_it_was_given() {
    let Asked {
        mut hub,
        owner,
        client,
        need,
    } = somebody_asks();
    let question = question_in(&hub.authorize(client, &need, at(0)).unwrap_err());
    let hour = Answer::For(Duration::from_secs(3600));
    hub.answer(owner, question, hour, at(1)).unwrap();
    for minute in 0..59 {
        assert!(hub.authorize(client, &need, at(2 + minute * 60)).is_ok());
    }
    assert!(hub.authorize(client, &need, at(3601)).is_err());
    assert_eq!(hub.questions(owner, at(3601)).unwrap().len(), 1);

    // Владелец задал права заново, пусть и такие же: прежнее «да» на них не распространяется.
    let question = hub.questions(owner, at(3601)).unwrap()[0].id;
    hub.answer(owner, question, hour, at(3601)).unwrap();
    assert!(hub.authorize(client, &need, at(3601)).is_ok());
    let same = rights(vec![grant(Right::Merge, Decision::Ask)]);
    hub.set_rights(owner, &connector("asker"), same, at(3601))
        .unwrap();
    assert!(hub.authorize(client, &need, at(3601)).is_err());

    // Вопросов без ответа у клиента не больше предела, а с обрывом они снимаются.
    let mut refusals = Vec::new();
    for variant in 2..5 {
        let need = Need::new(Right::Merge).in_variant(VariantId(variant));
        refusals.push(hub.authorize(client, &need, at(3601)).unwrap_err());
    }
    let reason = refusals[2].reason.as_deref();
    assert_eq!(reason, Some(reasons::TOO_MANY_QUESTIONS));
    assert_eq!(hub.questions(owner, at(3601)).unwrap().len(), 2);
    hub.disconnect(client, at(3602));
    assert_eq!(hub.questions(owner, at(3602)).unwrap(), []);
}

/// Папки сверяются на настоящем диске: со ссылками, «..» и файлами, которых ещё нет.
#[cfg(unix)]
mod folders {
    use super::*;
    use std::{
        fs, io,
        os::unix::fs::symlink,
        path::{Path, PathBuf},
        sync::atomic::{AtomicU32, Ordering},
    };

    struct Disk(PathBuf);

    impl Disk {
        /// `films` разрешена, `private` — нет, и из первой во вторую ведут ссылки.
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
            let name = format!("kernel-folders-{}-{number}", std::process::id());
            let root = std::env::temp_dir().join(name);
            for folder in ["films/day", "films-old", "private"] {
                fs::create_dir_all(root.join(folder)).unwrap();
            }
            fs::write(root.join("private/diary.txt"), "secret").unwrap();
            fs::write(root.join("films/day/one.mp4"), "video").unwrap();
            symlink(root.join("private"), root.join("films/escape")).unwrap();
            symlink(root.join("private/new.txt"), root.join("films/broken")).unwrap();
            symlink(root.join("films"), root.join("shortcut")).unwrap();
            Self(root)
        }

        fn path(&self, inside: &str) -> String {
            self.0.join(inside).display().to_string()
        }

        fn real(&self, inside: &str) -> Result<RealPath, PathProblem> {
            RealPath::find(&DiskFiles, &self.0.join(inside))
        }
    }

    impl Drop for Disk {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    fn in_folder(right: Right, decision: Decision, folder: String) -> Grant {
        let scope = Scope {
            folders: vec![folder],
            ..Scope::default()
        };
        scoped(right, decision, scope)
    }

    #[test]
    fn a_folder_is_a_wall() {
        let disk = Disk::new();
        let mut hub = hub();
        // Владелец назвал папку через ссылку: действует она на то, куда ссылка ведёт.
        let films = in_folder(Right::WriteFiles, Decision::Allow, disk.path("shortcut"));
        let link = join_guest(&mut hub, "writer", vec![films], at(0));
        let mut write = |path: &str| {
            let need = Need::new(Right::WriteFiles).at(disk.real(path).unwrap());
            hub.explain(link, &need, at(0)).unwrap()
        };
        for inside in [
            "films/day/one.mp4",
            "films/new.mp4",
            "films/new/deep/file.mp4",
            "shortcut/new.mp4",
            "films/day/../new.mp4",
            "films/missing/../new.mp4",
        ] {
            assert_eq!(write(inside).decision, Decision::Allow, "{inside}");
        }
        for outside in [
            "private/diary.txt",
            "films/escape/diary.txt",
            "films/escape/new.txt",
            "films/../private/new.txt",
            "films/missing/../../private/new.txt",
            // Настоящий родитель ссылки — не та папка, где она лежит.
            "films/escape/../films-old/new.mp4",
            "films-old/new.mp4",
        ] {
            let verdict = write(outside);
            assert_eq!(verdict.decision, Decision::Deny, "{outside}");
            assert_eq!(verdict.because, Because::OutsideFolders, "{outside}");
        }
    }

    #[test]
    fn an_unclear_path_is_not_a_path() {
        let disk = Disk::new();
        // Запись через такую ссылку создала бы файл в закрытой папке.
        let broken = disk.real("films/broken").unwrap_err();
        assert!(matches!(broken, PathProblem::BrokenLink(_)));
        assert_eq!(broken.refusal().code, RefusalCode::Forbidden);
        let relative = RealPath::find(&DiskFiles, Path::new("films/one.mp4"));
        assert_eq!(relative, Err(PathProblem::NotAbsolute));
        let through_a_file = disk.real("films/day/one.mp4/inside");
        assert!(matches!(
            through_a_file,
            Err(PathProblem::Unreadable { .. })
        ));
        symlink(disk.path("films/loop"), disk.path("films/loop")).unwrap();
        assert!(matches!(
            disk.real("films/loop"),
            Err(PathProblem::Unreadable { .. })
        ));
    }

    /// Диск, где одна папка не читается. Её путь — настоящий: временная папка сама бывает за ссылкой, так на macOS.
    struct Locked(PathBuf);

    impl Files for Locked {
        fn real_path(&self, path: &Path) -> io::Result<PathBuf> {
            let real = DiskFiles.real_path(path)?;
            if real.starts_with(&self.0) {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            Ok(real)
        }

        fn is_link(&self, path: &Path) -> io::Result<bool> {
            DiskFiles.is_link(path)
        }
    }

    /// Папка из выдачи не прочиталась: разрешение не действует, а запрет действует на всё.
    #[test]
    fn an_unreadable_grant_never_opens_anything() {
        let disk = Disk::new();
        let private = PathBuf::from(disk.path("private"));
        let locked = Locked(private.canonicalize().unwrap());
        let mut hub = hub();
        let grants = vec![
            in_folder(Right::ReadFiles, Decision::Deny, disk.path("private")),
            allow(Right::ReadFiles),
            in_folder(Right::WriteFiles, Decision::Allow, disk.path("private")),
        ];
        let rights = Rights::read(&locked, grants);
        assert_eq!(rights.problems().len(), 2, "владельцу об этом говорят");
        hub.load_rights(&connector("reader"), rights, at(0))
            .unwrap();
        let link = join_again(&mut hub, "reader", at(0));
        let film = disk.real("films/day/one.mp4").unwrap();
        let read = Need::new(Right::ReadFiles).at(film.clone());
        // Причина называет беду: запрет или не запрет — решить нечем, пока папку не прочесть.
        let unreadable = Because::FolderUnreadable;
        assert_eq!(why(&mut hub, link, &read, at(0)).1, unreadable);
        let write = Need::new(Right::WriteFiles).at(film);
        assert_eq!(why(&mut hub, link, &write, at(0)).1, unreadable);
    }

    /// Спросили про один файл — другой по этому ответу не записать.
    #[test]
    fn an_answer_opens_only_the_asked_file() {
        let disk = Disk::new();
        let mut hub = hub();
        let owner = join_owner(&mut hub, at(0));
        let grants = vec![
            in_folder(Right::WriteFiles, Decision::Allow, disk.path("films")),
            grant(Right::WriteFiles, Decision::Ask),
        ];
        let link = join_guest(&mut hub, "writer", grants, at(0));
        let write = |path: &str| Need::new(Right::WriteFiles).at(disk.real(path).unwrap());
        assert!(hub.authorize(link, &write("films/a.mp4"), at(0)).is_ok());
        let out = write("films-old/a.mp4");
        let question = question_in(&hub.authorize(link, &out, at(0)).unwrap_err());
        let asked = hub.questions(owner, at(0)).unwrap();
        let shown = asked[0].path.as_deref().unwrap();
        assert!(shown.ends_with("films-old/a.mp4"));
        let hour = Answer::For(Duration::from_secs(3600));
        hub.answer(owner, question, hour, at(0)).unwrap();
        assert!(hub.authorize(link, &out, at(1)).is_ok());
        let other = write("private/diary.txt");
        question_in(&hub.authorize(link, &other, at(1)).unwrap_err());
    }
}

/// Пакету нужны два права, и о каждом владелец просил спрашивать. Спрошено о них сразу, а ответы «один раз» ждут друг друга:
/// первый не пропадает, пока не дан второй.
#[test]
fn a_package_waits_for_all_its_answers_at_once() {
    let mut hub = hub();
    let owner = join_owner(&mut hub, at(0));
    let asks = [Right::EditDirectly, Right::CompileShaders];
    let grants = asks.map(|right| grant(right, Decision::Ask)).to_vec();
    let link = join_guest(&mut hub, "one", grants, at(0));
    let needs = asks.map(Need::new);
    let refusal = hub.authorize_all(link, &needs, at(0)).unwrap_err();
    assert_eq!(refusal.code, RefusalCode::NeedsConfirmation);
    let questions = hub.questions(owner, at(0)).unwrap();
    assert_eq!(questions.len(), 2, "{questions:?}");
    for question in questions {
        let refusal = hub.authorize_all(link, &needs, at(1)).unwrap_err();
        assert_eq!(refusal.code, RefusalCode::NeedsConfirmation);
        hub.answer(owner, question.id, Answer::Once, at(1)).unwrap();
    }
    // Прикидка ответов не тратит, настоящая правка тратит оба.
    hub.foresee_all(link, &needs, at(2)).unwrap();
    let permits = hub.authorize_all(link, &needs, at(2)).unwrap();
    assert_eq!(permits.len(), 2);
    hub.confirm_all(&permits, at(2)).unwrap();
    let again = hub.authorize_all(link, &needs, at(2)).unwrap_err();
    assert_eq!(again.code, RefusalCode::NeedsConfirmation);
}

/// Одного права нет вовсе. Владельца о другом не беспокоят, а клиент узнаёт, чего ему не хватает.
#[test]
fn a_package_with_a_forbidden_part_asks_nothing() {
    let mut hub = hub();
    let owner = join_owner(&mut hub, at(0));
    let grants = vec![grant(Right::EditDirectly, Decision::Ask)];
    let link = join_guest(&mut hub, "one", grants, at(0));
    let needs = [Right::EditDirectly, Right::CompileShaders].map(Need::new);
    let refusal = hub.authorize_all(link, &needs, at(0)).unwrap_err();
    assert_eq!(refusal.code, RefusalCode::Forbidden);
    assert_eq!(refusal.missing_right, Some(Right::CompileShaders));
    assert_eq!(hub.questions(owner, at(0)).unwrap(), []);
}
