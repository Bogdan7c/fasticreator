//! Порядок сложения прав против простой независимой модели: перебираются все сочетания источников. Таблица порядка — в
//! `docs/core/contracts.md`, §8; модель здесь повторяет именно её и ничего не берёт из `decide`.
use super::*;
use document::test_support::full_path;
use protocol::{ClientId, ClientRule, ProjectId, Refusal, VariantId};
use std::{
    io,
    path::{Path, PathBuf},
};

/// Диск без ссылок, на котором всё внутри `/locked` прочесть нельзя.
///
/// Все пути здесь пишут по-юниксовому и переводят в полные: без буквы диска Windows права честно отказывают.
struct LockedFiles;

impl Files for LockedFiles {
    fn real_path(&self, path: &Path) -> io::Result<PathBuf> {
        if path.starts_with(full_path("/locked")) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(path.to_path_buf())
    }

    fn is_link(&self, _: &Path) -> io::Result<bool> {
        Ok(false)
    }
}

const NOW: u64 = 1_000;
const MOST: u64 = 10;
const VARIANT: VariantId = VariantId(7);

/// Диск, где у корня настоящее имя не то, которым его назвали, а кроме корня ничего нет. Так отвечает Windows: корень `E:\` — это
/// `\\?\E:\`.
struct RespelledRoot;

impl Files for RespelledRoot {
    fn real_path(&self, path: &Path) -> io::Result<PathBuf> {
        match path.parent() {
            None => Ok(path.join("real")),
            Some(_) => Err(io::ErrorKind::NotFound.into()),
        }
    }

    fn is_link(&self, _: &Path) -> io::Result<bool> {
        Err(io::ErrorKind::NotFound.into())
    }
}

/// Файл, которого ещё нет прямо в корне, лежит внутри корня: экспорт в корень флешки не должен выйти «вне разрешённых папок».
#[test]
fn a_new_file_right_in_the_root_is_inside_the_root() {
    let find =
        |rooted: &str| RealPath::find(&RespelledRoot, Path::new(&full_path(rooted))).unwrap();
    let (root, file) = (find("/"), find("/film.mp4"));
    assert!(file.is_inside(&root), "{file:?} {root:?}");
    assert!(find("/films/day.mp4").is_inside(&root));
}

/// Что сказано строкой: своей или роли.
type Said = Option<Decision>;

const SAID: [Said; 4] = [
    None,
    Some(Decision::Deny),
    Some(Decision::Ask),
    Some(Decision::Allow),
];
const RULES: [ClientRule; 4] = [
    ClientRule::AsConnector,
    ClientRule::Ask,
    ClientRule::Deny,
    ClientRule::AllowWhileHere,
];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Term {
    None,
    Live,
    Passed,
}

/// Где лежит нужный файл по отношению к папкам. К праву не о файлах не относится.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    Inside,
    Outside,
    Unreadable,
    NoFolders,
    /// Папки названы на самой строке, а у программы их не называли вовсе.
    OnLine,
    /// Строка называет папку уже, чем у программы, и файл вне неё.
    Narrowed,
}

/// Чем ограничена сама строка.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Limit {
    None,
    Expired,
    OtherVariant,
    /// Просят больше, чем разрешено отдать.
    TooMuch,
    /// Всё разрешённое уже отдано.
    UsedUp,
}

#[derive(Clone, Copy, Debug)]
struct Case {
    right: Right,
    own: Said,
    role: Said,
    rule: ClientRule,
    term: Term,
    place: Place,
    limit: Limit,
}

/// Независимая модель: таблица из договора, по порядку.
fn expected(case: Case) -> Decision {
    let is_file = case.right == Right::ReadFiles;
    // 1. Общий срок коннектора.
    if case.term == Term::Passed {
        return Decision::Deny;
    }
    // 2. Своё слово заменяет слово роли.
    let Some(written) = case.own.or(case.role) else {
        // 3. Не названное открывает только разрешение «пока не отключится», и только не на файлы.
        let is_given = case.rule == ClientRule::AllowWhileHere && !is_file;
        return if is_given {
            Decision::Allow
        } else {
            Decision::Deny
        };
    };
    // 4. Пределы строки: не подошла — нельзя. Запрет оттого, что кончились байты, не кончается.
    let is_about_bytes = matches!(case.limit, Limit::TooMuch | Limit::UsedUp);
    if case.limit != Limit::None && !(is_about_bytes && written == Decision::Deny) {
        return Decision::Deny;
    }
    // 5. Папки: разрешение и вопрос действуют только внутри прочитанной папки программы.
    if is_file && !matches!(case.place, Place::Inside | Place::OnLine) {
        return Decision::Deny;
    }
    // 6. Решение об этом подключении.
    match (case.rule, written) {
        (ClientRule::Deny, _) => Decision::Deny,
        (ClientRule::Ask, Decision::Allow) => Decision::Ask,
        (ClientRule::AllowWhileHere, Decision::Ask) => Decision::Allow,
        (ClientRule::AllowWhileHere, Decision::Deny) if !is_file => Decision::Allow,
        (_, written) => written,
    }
}

/// Есть ли право хоть где-то: то же самое о самой удачной просьбе.
fn expected_somewhere(case: Case) -> Decision {
    let place = match case.place {
        Place::Outside | Place::Narrowed => Place::Inside,
        place => place,
    };
    let limit = match case.limit {
        Limit::OtherVariant | Limit::TooMuch => Limit::None,
        limit => limit,
    };
    expected(Case {
        place,
        limit,
        ..case
    })
}

fn line(case: Case, decision: Decision) -> Grant {
    let mut scope = Scope::default();
    match case.limit {
        Limit::None => {}
        Limit::Expired => scope.until = Some(NOW - 1),
        Limit::OtherVariant => scope.variants = vec![VariantId::MAIN],
        Limit::TooMuch | Limit::UsedUp => scope.most_bytes = Some(MOST),
    }
    if case.right == Right::ReadFiles {
        match case.place {
            Place::OnLine => scope.folders = vec![full_path("/films")],
            Place::Narrowed => scope.folders = vec![full_path("/films/cuts")],
            _ => {}
        }
    }
    Grant {
        right: case.right,
        decision,
        scope,
    }
}

fn charter(case: Case) -> Charter {
    let folders = match case.place {
        _ if case.right != Right::ReadFiles => Some(Vec::new()),
        Place::OnLine => None,
        Place::NoFolders => Some(Vec::new()),
        Place::Unreadable => Some(vec![full_path("/locked/films")]),
        _ => Some(vec![full_path("/films")]),
    };
    Charter {
        own: case.own.map(|said| line(case, said)).into_iter().collect(),
        role: case.role.map(|said| line(case, said)).into_iter().collect(),
        until: match case.term {
            Term::None => None,
            Term::Live => Some(NOW + 1_000),
            Term::Passed => Some(NOW),
        },
        folders,
    }
}

/// Настоящий путь на подставном диске.
fn real(rooted: &str) -> RealPath {
    RealPath::find(&LockedFiles, Path::new(&full_path(rooted))).unwrap()
}

fn need(case: Case) -> Need {
    let file = match case.place {
        Place::Outside => "/music/take.wav",
        _ => "/films/take.mov",
    };
    let file = real(file);
    let need = Need::new(case.right).in_variant(match case.limit {
        Limit::OtherVariant => VARIANT,
        _ => VariantId::MAIN,
    });
    let need = if case.right == Right::ReadFiles {
        need.at(file)
    } else {
        need
    };
    match case.limit {
        Limit::TooMuch => need.sending(MOST + 1),
        _ => need.sending(1),
    }
}

fn every_case() -> Vec<Case> {
    let mut cases = Vec::new();
    let places = [
        Place::Inside,
        Place::Outside,
        Place::Unreadable,
        Place::NoFolders,
        Place::OnLine,
        Place::Narrowed,
    ];
    let limits = [
        Limit::None,
        Limit::Expired,
        Limit::OtherVariant,
        Limit::TooMuch,
        Limit::UsedUp,
    ];
    for right in [Right::ReadFiles, Right::Export] {
        // Праву не о файлах место безразлично: лишних повторов не заводят.
        let places = if right == Right::ReadFiles {
            &places[..]
        } else {
            &places[..1]
        };
        for own in SAID {
            for role in SAID {
                for rule in RULES {
                    for term in [Term::None, Term::Live, Term::Passed] {
                        for &place in places {
                            for limit in limits {
                                cases.push(Case {
                                    right,
                                    own,
                                    role,
                                    rule,
                                    term,
                                    place,
                                    limit,
                                });
                            }
                        }
                    }
                }
            }
        }
    }
    cases
}

/// Счёт отданного: у исчерпанной строки он полон.
fn spent_for(case: Case, rights: &Rights) -> Spending {
    let mut spent = Spending::default();
    if case.limit == Limit::UsedUp && (case.own.is_some() || case.role.is_some()) {
        let verdict = Verdict {
            decision: Decision::Allow,
            because: Because::Granted,
            grant: Some(0),
        };
        rights.spend(verdict, MOST, &mut spent);
    }
    spent
}

/// Просьба, ответ об одном праве целиком, список выдач, «есть ли хоть где-то» и повторная сверка выданного говорят одно.
#[test]
fn every_combination_of_sources_follows_the_written_order() {
    let cases = every_case();
    // Своё и роль, решение о подключении, срок, место (у права не о файлах оно одно) и предел строки.
    assert_eq!(cases.len(), 4 * 4 * 4 * 3 * (6 + 1) * 5, "перебор усох");
    for case in cases {
        let rights = Rights::read_charter(&LockedFiles, charter(case));
        let mut personal = Personal::default();
        personal.set(case.right, case.rule);
        let effective = Effective {
            rights: &rights,
            personal: &personal,
        };
        let spent = spent_for(case, &rights);
        let need = need(case);

        let verdict = effective.judge(&need, NOW, &spent);
        assert_eq!(verdict.decision, expected(case), "{case:?} {verdict:?}");

        let ruling = effective.ruling(case.right, NOW, &spent);
        let somewhere = expected_somewhere(case);
        assert_eq!(ruling.decision, somewhere, "{case:?} {ruling:?}");
        let lifted = expected_somewhere(Case {
            rule: ClientRule::AllowWhileHere,
            ..case
        });
        let can_be_lifted = somewhere != Decision::Allow && lifted == Decision::Allow;
        assert_eq!(ruling.can_be_lifted, can_be_lifted, "{case:?} {ruling:?}");
        if ruling.decision == Decision::Allow {
            assert!(!ruling.grants.is_empty(), "{case:?}");
        }
        // Счёт отданного в список не входит: он показывает выданное, а не остаток.
        if case.limit != Limit::UsedUp {
            let is_allowed = effective.allows_somewhere(case.right, NOW);
            assert_eq!(is_allowed, somewhere == Decision::Allow, "{case:?}");
        }
        let of_list = effective.grants(NOW);
        let of_list = of_list.iter().filter(|own| own.right == case.right);
        assert!(of_list.eq(ruling.grants.iter()), "{case:?}");

        if !matches!(case.limit, Limit::TooMuch | Limit::UsedUp) {
            let permit = Permit {
                client: ClientId(1),
                need: need.clone(),
                basis: Basis::Grant,
                given_in: rights.here.clone(),
                also: Vec::new(),
            };
            let honoured = effective.honours(&permit, NOW);
            let is_allowed = verdict.decision == Decision::Allow;
            assert_eq!(honoured.is_ok(), is_allowed, "{case:?} {honoured:?}");
        }
    }
}

/// Одна строка из нескольких о файлах: где какая действует и чего она не даёт.
fn folders_of(lines: &[(Decision, &str)]) -> Rights {
    let grants = lines.iter().map(|(decision, folder)| Grant {
        right: Right::WriteFiles,
        decision: *decision,
        scope: Scope {
            // Несколько папок одной строки пишут через запятую.
            folders: folder.split(',').map(full_path).collect(),
            ..Scope::default()
        },
    });
    Rights::read(&LockedFiles, grants.collect())
}

/// Несколько строк о папках: «есть хоть где-то» ровно тогда, когда есть файл, на который правда можно.
#[test]
fn several_lines_about_folders_agree_with_the_requests_they_answer() {
    use Decision::{Allow, Ask, Deny};
    let files = ["/a/x/f", "/a/y/f", "/b/f", "/c/f"];
    let lists: [&[(Decision, &str)]; 7] = [
        &[(Deny, "/a"), (Allow, "/b")],
        &[(Deny, "/a"), (Allow, "/a/x")],
        &[(Deny, "/a/x"), (Allow, "/a")],
        &[(Ask, "/a"), (Allow, "/a/x")],
        &[(Allow, "/a"), (Deny, "/a")],
        &[(Ask, "/locked"), (Allow, "/b")],
        &[(Deny, "/locked"), (Allow, "/b")],
    ];
    for lines in lists {
        let rights = folders_of(lines);
        let personal = Personal::default();
        let effective = Effective {
            rights: &rights,
            personal: &personal,
        };
        let is_allowed = files.iter().any(|file| {
            let need = Need::new(Right::WriteFiles).at(real(file));
            let verdict = effective.judge(&need, NOW, &Spending::default());
            verdict.decision == Decision::Allow
        });
        let ruling = effective.ruling(Right::WriteFiles, NOW, &Spending::default());
        assert_eq!(
            ruling.decision == Decision::Allow,
            is_allowed,
            "{lines:?} {ruling:?}"
        );
        assert_eq!(
            effective.allows_somewhere(Right::WriteFiles, NOW),
            is_allowed,
            "{lines:?}"
        );
    }
}

/// Папка открыта ровно тогда, когда в ней есть файл, о котором просьба не кончится отказом: так карточка подписывает `off` каждую папку отдельно.
#[test]
fn a_folder_is_open_when_some_file_in_it_is() {
    use Decision::{Allow, Ask, Deny};
    let folders = ["/a", "/a/x", "/b", "/c"];
    let files = ["/a/f", "/a/x/f", "/a/y/f", "/b/f", "/c/f"];
    // Все списки из одной и из двух строк, в том числе с двумя папками в строке: запрет может закрыть половину строки ниже.
    let places = ["/a", "/a/x", "/b", "/locked"];
    let mut folder_sets: Vec<String> = places.iter().map(ToString::to_string).collect();
    for (at, one) in places.iter().enumerate() {
        let rest = places.iter().skip(at + 1);
        folder_sets.extend(rest.map(|other| format!("{one},{other}")));
    }
    let lines: Vec<(Decision, &str)> = [Allow, Ask, Deny]
        .into_iter()
        .flat_map(|decision| folder_sets.iter().map(move |set| (decision, set.as_str())))
        .collect();
    let mut lists: Vec<Vec<(Decision, &str)>> = vec![Vec::new()];
    for first in &lines {
        lists.push(vec![*first]);
        lists.extend(lines.iter().map(|second| vec![*first, *second]));
    }
    for lines in &lists {
        let rights = folders_of(lines);
        let personal = Personal::default();
        let effective = Effective {
            rights: &rights,
            personal: &personal,
        };
        for folder in folders {
            let is_open = files.iter().any(|file| {
                let need = Need::new(Right::WriteFiles).at(real(file));
                let verdict = effective.judge(&need, NOW, &Spending::default());
                Path::new(file).starts_with(folder) && verdict.decision != Deny
            });
            let place = real(folder);
            assert_eq!(
                effective.opens_in(Right::WriteFiles, &place, NOW),
                is_open,
                "{folder}: {lines:?}"
            );
        }
    }
}

/// Несколько запретов сверху вместе закрывают всё, что открывает строка ниже: права «хоть где-то» тогда нет — ни по веткам, ни по
/// папкам. Открыт остался хоть один кусок — право есть.
#[test]
fn lines_above_hide_a_line_below_only_together() {
    let (first, second) = (VariantId(1), VariantId(2));
    let branches = |decision, variants: &[VariantId]| Grant {
        right: Right::WriteFiles,
        decision,
        scope: Scope {
            variants: variants.to_vec(),
            folders: vec![full_path("/a")],
            ..Scope::default()
        },
    };
    let folders = |decision, folders: &[&str]| Grant {
        right: Right::WriteFiles,
        decision,
        scope: Scope {
            folders: folders.iter().map(|own| full_path(own)).collect(),
            ..Scope::default()
        },
    };
    use Decision::{Allow, Deny};
    let cases = [
        (
            vec![
                branches(Deny, &[first]),
                branches(Deny, &[second]),
                branches(Allow, &[first, second]),
            ],
            Deny,
        ),
        (
            vec![branches(Deny, &[first]), branches(Allow, &[first, second])],
            Allow,
        ),
        (
            vec![
                folders(Deny, &["/a"]),
                folders(Deny, &["/b"]),
                folders(Allow, &["/a", "/b"]),
            ],
            Deny,
        ),
        (
            vec![folders(Deny, &["/a"]), folders(Allow, &["/a", "/b"])],
            Allow,
        ),
    ];
    for (grants, wanted) in cases {
        let told = format!("{grants:?}");
        let rights = Rights::read(&LockedFiles, grants);
        let personal = Personal::default();
        let effective = Effective {
            rights: &rights,
            personal: &personal,
        };
        let ruling = effective.ruling(Right::WriteFiles, NOW, &Spending::default());
        assert_eq!(ruling.decision, wanted, "{told}");
        assert_eq!(
            effective.allows_somewhere(Right::WriteFiles, NOW),
            wanted == Allow,
            "{told}"
        );
    }
}

/// Право на ветку чужого проекта сейчас не открывает ничего, и список его не показывает.
#[test]
fn a_variant_of_another_project_is_not_listed() {
    let grant = Grant {
        right: Right::Export,
        decision: Decision::Allow,
        scope: Scope {
            variants: vec![VARIANT],
            project: Some(ProjectId::new("other").unwrap()),
            ..Scope::default()
        },
    };
    let mut rights = Rights::read(&LockedFiles, vec![grant]);
    rights.act_in(&Names::of(ProjectId::new("this").unwrap()));
    let ruling = rights.rulings(NOW);
    let own = ruling
        .iter()
        .find(|own| own.right == Right::Export)
        .unwrap();
    assert_eq!(
        (own.decision, own.because, own.grants.len()),
        (Decision::Deny, Because::OtherProject, 0)
    );
    let need = Need::new(Right::Export).in_variant(VARIANT);
    let personal = Personal::default();
    let effective = Effective {
        rights: &rights,
        personal: &personal,
    };
    let verdict = effective.judge(&need, NOW, &Spending::default());
    let refusal: Refusal = verdict.refusal(&need);
    assert_eq!(refusal.missing_right, Some(Right::Export));
}
