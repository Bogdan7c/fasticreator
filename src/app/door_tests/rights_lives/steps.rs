//! Действия человека: каждое — щелчки по странице (или то, что страница поручает приложению), а не правка списка напрямую.
//! Шаг, которому на странице не за что взяться, не делается вовсе.

use super::{
    super::*,
    Folder, World,
    page::{Choice, Knob, Shown, beside, is_on, label_of, nodes, role_of, same_line},
};
use crate::app::random_edits_tests::Dice;
use egui::accesskit::Role;
use egui_kittest::Node;

/// Срок из списка «Works».
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Term {
    Forever,
    Hour,
    Day,
    Week,
}

impl Term {
    const ALL: [Self; 4] = [Self::Forever, Self::Hour, Self::Day, Self::Week];

    fn label(self) -> &'static str {
        match self {
            Self::Forever => "Until I turn it off",
            Self::Hour => "1 hour",
            Self::Day => "1 day",
            Self::Week => "7 days",
        }
    }
}

/// Чего не досчитались в файле, записанном руками.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Loss {
    /// Общего списка папок программы; на выдачах папки остались.
    FolderList,
    Term,
    /// Срок уже прошёл: файл принесли с другой машины или из прошлого.
    TermPassed,
    WornRole,
    RoleList,
    Memory,
    /// Одна из строк прав.
    Grant,
    /// Файл прежней версии, без ролей.
    OldVersion,
}

impl Loss {
    const ALL: [Self; 8] = [
        Self::FolderList,
        Self::Term,
        Self::TermPassed,
        Self::WornRole,
        Self::RoleList,
        Self::Memory,
        Self::Grant,
        Self::OldVersion,
    ];
}

/// Один шаг цепочки. Записан целиком, чтобы цепочку можно было повторить и укоротить.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    AddProgram,
    /// Раскрыть карточку другой программы.
    Open(usize),
    Level(Level),
    Answer(Right, Choice),
    Switch(Knob),
    Export(Decision),
    Works(Term),
    AddFolder(Folder),
    RemoveFolder(Folder),
    MakeRole,
    Wear(usize),
    TakeOff,
    DeleteRole(usize),
    RenameRole(usize),
    RoleAnswer(usize, Right, Choice),
    Rename,
    NewSecret,
    TurnOff,
    TurnOn,
    Reopen,
    /// Закрыли, поправили файл руками, открыли.
    ByHand(Loss),
}

/// Сколько программ и ролей бывает в одной жизни: с двумя уже видно, что правка одной задела другую.
const MOST_PROGRAMS: usize = 2;
const MOST_ROLES: usize = 2;

/// Род действий: в жизни участвуют не все, и с каким весом.
#[derive(Debug, Clone, Copy)]
enum Kind {
    Programs,
    Level,
    Answer,
    Card,
    Folder,
    Role,
    RoleEdit,
    Door,
    ByHand,
}

/// Что бывает в одной жизни. Всё сразу в сорок шагов не помещается: длинная нужная цепочка тонет среди прочего. Поэтому
/// каждая жизнь берёт свою долю родов и прав, а папки есть всегда.
pub(super) struct Mix {
    /// Кости шага: род стоит здесь столько раз, каков его вес.
    kinds: Vec<Kind>,
    /// Спрашивают ли только о правах на файлы.
    is_about_files: bool,
}

impl Mix {
    pub(super) fn of(dice: &mut Dice) -> Self {
        use Kind::{Answer, ByHand, Card, Door, Level, Programs, Role, RoleEdit};
        let mut kinds = vec![Kind::Folder; 10];
        let optional = [
            (Programs, 2),
            (Level, 5),
            (Answer, 8),
            (Card, 5),
            (Role, 8),
            (RoleEdit, 2),
            (Door, 3),
            (ByHand, 2),
        ];
        for (kind, weight) in optional {
            if dice.roll(5) > 1 {
                kinds.extend(std::iter::repeat_n(kind, weight));
            }
        }
        Self {
            kinds,
            is_about_files: dice.roll(2) == 0,
        }
    }

    fn some_right(&self, dice: &mut Dice) -> Right {
        if self.is_about_files || dice.roll(2) == 0 {
            dice.pick(&[Right::ReadFiles, Right::WriteFiles])
        } else {
            dice.pick(Right::ALL)
        }
    }

    /// Что человек часто делает следом с тем, что только что тронул: дал папку — решает про файлы, решил — убирает папку,
    /// убрал последнюю — разбирается с ролью, а потом папку возвращает. Без этого длинные связные цепочки почти не выпадают.
    /// `None` — как кость ляжет.
    pub(super) fn follows(
        &self,
        dice: &mut Dice,
        last: Option<Step>,
        page: &Shown,
    ) -> Option<Step> {
        if dice.roll(2) == 0 {
            return None;
        }
        let folder = dice.pick(&Folder::ALL);
        let listed = page.folders.iter().next().copied();
        let role = dice.roll(MOST_ROLES);
        match last? {
            Step::MakeRole | Step::Wear(_) if page.folders.is_empty() => {
                Some(Step::AddFolder(folder))
            }
            Step::AddFolder(_) => {
                let choice = dice.pick(&[Choice::Yes, Choice::Ask, Choice::No]);
                Some(Step::Answer(self.some_right(dice), choice))
            }
            Step::Answer(..) => listed.map(Step::RemoveFolder),
            Step::RemoveFolder(_) if page.folders.is_empty() => Some(dice.pick(&[
                Step::DeleteRole(role),
                Step::TakeOff,
                Step::Wear(role),
                Step::AddFolder(folder),
                Step::Works(Term::Day),
            ])),
            Step::DeleteRole(_) | Step::TakeOff | Step::ByHand(_) => {
                Some(dice.pick(&[Step::AddFolder(folder), Step::Works(Term::Day)]))
            }
            // Срок и тумблер прав на файлы не называют: следующая папка обязана открыться так же, как без них.
            Step::Works(_) | Step::Switch(_) | Step::Export(_) if page.folders.is_empty() => {
                Some(Step::AddFolder(folder))
            }
            _ => None,
        }
    }

    /// Следующий шаг этой жизни.
    pub(super) fn next(&self, dice: &mut Dice) -> Step {
        let folder = dice.pick(&Folder::ALL);
        let role = dice.roll(MOST_ROLES);
        match self.kinds[dice.roll(self.kinds.len())] {
            Kind::Programs => dice.pick(&[Step::AddProgram, Step::Open(0), Step::Open(1)]),
            Kind::Level => Step::Level(dice.pick(&Level::ALL)),
            Kind::Answer => {
                let choices = [
                    Choice::No,
                    Choice::No,
                    Choice::Yes,
                    Choice::Yes,
                    Choice::Ask,
                    Choice::Role,
                ];
                Step::Answer(self.some_right(dice), dice.pick(&choices))
            }
            Kind::Card => {
                let exports = [Decision::Deny, Decision::Ask, Decision::Allow];
                match dice.roll(3) {
                    0 => Step::Switch(dice.pick(&Knob::ALL)),
                    1 => Step::Export(dice.pick(&exports)),
                    _ => Step::Works(dice.pick(&Term::ALL)),
                }
            }
            Kind::Folder => dice.pick(&[Step::AddFolder(folder), Step::RemoveFolder(folder)]),
            Kind::Role => dice.pick(&[
                Step::MakeRole,
                Step::Wear(role),
                Step::Wear(role),
                Step::TakeOff,
                Step::DeleteRole(role),
                Step::DeleteRole(role),
            ]),
            Kind::RoleEdit => {
                let choices = [Choice::No, Choice::Ask, Choice::Yes];
                let answer = Step::RoleAnswer(role, self.some_right(dice), dice.pick(&choices));
                dice.pick(&[answer, answer, Step::RenameRole(role)])
            }
            Kind::Door => dice.pick(&[
                Step::Rename,
                Step::NewSecret,
                Step::TurnOff,
                Step::TurnOn,
                Step::Reopen,
            ]),
            // Папки без общего списка — самый частый из недописанных файлов: он и выпадает чаще.
            Kind::ByHand => match dice.roll(3) {
                0 => Step::ByHand(Loss::FolderList),
                _ => Step::ByHand(dice.pick(&Loss::ALL)),
            },
        }
    }
}

/// Нажимает узел, как это делает чтец экрана: прокручивать до него незачем.
fn click<'a>(window: &'a Window, find: impl FnOnce(&'a Window) -> Option<Node<'a>>) -> bool {
    match find(window) {
        Some(node) => node.click_accesskit(),
        None => return false,
    }
    true
}

fn tap(world: &mut World, find: impl for<'a> FnOnce(&'a Window) -> Option<Node<'a>>) -> bool {
    let window = &mut world.bench.window;
    let is_done = click(window, find);
    // Нажатие доходит в первом кадре, а сделанное им видно во втором. Нажимать было нечего — и кадров незачем.
    if is_done {
        window.harness.run_steps(2);
    }
    is_done
}

fn button<'a>(window: &'a Window, label: &str) -> Option<Node<'a>> {
    nodes(window)
        .into_iter()
        .find(|node| role_of(node) == Role::Button && label_of(node) == label)
}

/// Кнопка номер `number` сверху вниз среди одинаково подписанных: карточки ролей идут друг под другом.
fn nth_button<'a>(window: &'a Window, label: &str, number: usize) -> Option<Node<'a>> {
    let mut found: Vec<_> = nodes(window)
        .into_iter()
        .filter(|node| role_of(node) == Role::Button && label_of(node) == label)
        .collect();
    found.sort_by(|one, other| one.rect().top().total_cmp(&other.rect().top()));
    found.into_iter().nth(number)
}

fn checkbox<'a>(window: &'a Window, label: &str) -> Option<Node<'a>> {
    nodes(window)
        .into_iter()
        .find(|node| role_of(node) == Role::CheckBox && label_of(node) == label)
}

/// Сегмент в строке права.
fn segment<'a>(window: &'a Window, right: Right, choice: Choice) -> Option<Node<'a>> {
    use egui_kittest::kittest::NodeT as _;
    let group = nodes(window)
        .into_iter()
        .find(|node| role_of(node) == Role::Group && label_of(node) == words::title(right))?;
    group
        .children_recursive()
        .find(|node| is_on(node).is_some() && label_of(node) == choice.label())
}

/// Сегмент вывода видео на первом уровне: он на одной строке с «Ask me».
fn export<'a>(window: &'a Window, decision: Decision) -> Option<Node<'a>> {
    let label = match decision {
        Decision::Deny => "No",
        Decision::Ask => "Ask me",
        Decision::Allow => "Yes",
    };
    let all = nodes(window);
    let line = *all
        .iter()
        .find(|node| label_of(node) == "Ask me" && is_on(node).is_some())?;
    all.into_iter()
        .find(|node| label_of(node) == label && is_on(node).is_some() && same_line(node, &line))
}

/// Раскрывает список и берёт в нём пункт.
fn choose(world: &mut World, list: &str, item: &str) -> bool {
    let opened = tap(world, |window| {
        nodes(window)
            .into_iter()
            .find(|node| role_of(node) == Role::ComboBox && label_of(node) == list)
    });
    opened && tap(world, |window| button(window, item))
}

/// Пишет в поле с этой подписью.
fn write(world: &mut World, field: &str, text: &str) -> bool {
    let window = &mut world.bench.window;
    let find = |window: &Window| {
        nodes(window)
            .into_iter()
            .find(|node| role_of(node) == Role::TextInput && label_of(node) == field)
            .map(|node| node.focus())
    };
    if find(window).is_none() {
        return false;
    }
    window.settle();
    // В поле мог остаться прежний набор: человек пишет поверх него, а не следом.
    window
        .harness
        .key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    window.settle();
    window.harness.get_by_label(field).type_text(text);
    window.settle();
    true
}

impl World {
    /// Заводит программу кнопками страницы и раскрывает её карточку.
    pub(super) fn add_program(&mut self) -> bool {
        let name = format!("Program {}", self.programs.len() + 1);
        if !tap(self, |window| button(window, "Add connection…"))
            || !write(self, "Name of the connection", &name)
            || !tap(self, |window| button(window, "Add"))
        {
            return false;
        }
        tap(self, |window| button(window, "Done"));
        self.programs.push(name);
        self.focus = self.programs.len() - 1;
        self.show_everything();
        true
    }

    /// Раскрывает карточку нынешней программы целиком.
    pub(super) fn show_everything(&mut self) {
        let name = self.programs[self.focus].clone();
        let is_open = beside(&self.bench.window, &name, "Close").is_some();
        if !is_open {
            tap(self, |window| beside(window, &name, "Change…"));
        }
        // Читать не ту карточку — судить не о той программе.
        assert!(
            beside(&self.bench.window, &name, "Close").is_some(),
            "карточка «{name}» не раскрылась"
        );
        tap(self, |window| button(window, words::ALL_RIGHTS));
    }

    /// Делает шаг. `false` — на странице ему не за что взяться.
    pub(super) fn act(&mut self, step: Step) -> bool {
        let name = self.programs[self.focus].clone();
        match step {
            Step::AddProgram => self.programs.len() < MOST_PROGRAMS && self.add_program(),
            Step::Open(number) => {
                if number >= self.programs.len() || number == self.focus {
                    return false;
                }
                self.focus = number;
                self.show_everything();
                true
            }
            Step::Level(level) => tap(self, |window| {
                nodes(window)
                    .into_iter()
                    .find(|node| label_of(node) == level.title() && is_on(node).is_some())
            }),
            Step::Answer(right, choice) => tap(self, |window| segment(window, right, choice)),
            Step::Switch(knob) => tap(self, |window| checkbox(window, knob.label())),
            Step::Export(decision) => tap(self, |window| export(window, decision)),
            Step::Works(term) => choose(self, "Works", term.label()),
            Step::AddFolder(folder) => {
                if self.seen.folders.contains(&folder) {
                    return false;
                }
                // «Add folder…» открывает системный диалог; это то, что приложение делает с его ответом.
                let Some(connector) = self.connector(&name) else {
                    return false;
                };
                let path = PathBuf::from(&self.folders[folder as usize]);
                self.bench.window.app().open_folder_to(&connector, &path);
                self.bench.window.settle();
                true
            }
            Step::RemoveFolder(folder) => {
                let path = self.folders[folder as usize].clone();
                tap(self, |window| beside(window, &path, "Remove"))
            }
            Step::MakeRole => {
                if self.role_names().len() >= MOST_ROLES {
                    return false;
                }
                self.roles_made += 1;
                let role = format!("Role {}", self.roles_made);
                write(self, "Name of the new role", &role)
                    && tap(self, |window| button(window, words::MAKE_ROLE))
            }
            Step::Wear(number) => {
                let Some(role) = self.role_names().get(number).cloned() else {
                    return false;
                };
                choose(self, "Role", &role)
            }
            Step::TakeOff => tap(self, |window| button(window, words::TAKE_OFF_ROLE)),
            Step::DeleteRole(number) => tap(self, |window| {
                nth_button(window, words::DELETE_ROLE, number)
            }),
            Step::RenameRole(number) => {
                self.roles_made += 1;
                let role = format!("Role {}", self.roles_made);
                self.in_role_card(number, |world| {
                    write(world, "New name of the role", &role)
                        && tap(world, |window| button(window, "Rename role"))
                })
            }
            Step::RoleAnswer(number, right, choice) => self.in_role_card(number, |world| {
                tap(world, |window| segment(window, right, choice))
            }),
            Step::Rename => {
                let fresh = format!("{name} again");
                let is_done =
                    write(self, "New name", &fresh) && tap(self, |window| button(window, "Rename"));
                if is_done {
                    self.programs[self.focus] = fresh;
                }
                is_done
            }
            Step::NewSecret => {
                let is_done = tap(self, |window| button(window, "New secret"));
                tap(self, |window| button(window, "Done"));
                is_done
            }
            Step::TurnOff => tap(self, |window| beside(window, &name, "Turn off")),
            Step::TurnOn => tap(self, |window| beside(window, &name, "Turn on")),
            Step::Reopen => {
                self.reopen(None);
                true
            }
            Step::ByHand(loss) => {
                self.reopen(Some(loss));
                true
            }
        }
    }

    /// Список прав программы прячется, чтобы на странице остались только строки прав роли.
    fn in_role_card(&mut self, number: usize, act: impl FnOnce(&mut Self) -> bool) -> bool {
        if number >= self.role_names().len() {
            return false;
        }
        tap(self, |window| button(window, words::HIDE_RIGHTS));
        let opened = tap(self, |window| nth_button(window, "Change role…", number));
        let is_done = opened && act(self);
        tap(self, |window| button(window, "Close role"));
        tap(self, |window| button(window, words::ALL_RIGHTS));
        is_done
    }
}
