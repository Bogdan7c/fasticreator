//! Имя действия ядра, до которого доводит управление окна, и то, о ком оно.
//!
//! Имя лежит в дереве доступности, `author_id` узла: там его находят чтение «где это в окне», проверки и помощники человека. Дерево строят, только когда его кто-то
//! слушает, поэтому в обычной работе о каждом месте спрашивают одно: слушают ли.
//!
//! Называют и одно управление, и всё, что нарисовано за один раз. Ближнее имя сильнее дальнего: раздел назвали целиком, а кнопка в нём доводит до другого —
//! остаётся то, которое дали ей самой.
//!
//! О ком управление, тоже говорят там, где рисуют: кнопки двух эффектов подписаны одинаково, а правят разное. Круги здесь складываются, ближний первым: эффект, и клип,
//! на котором он лежит, и дорожка под ними.
use super::drawn::Mark;
use egui::{
    Response, Ui,
    accesskit::{Node, Role},
};
use std::{fmt::Display, iter};

/// Чем разделены имена, когда управление умеет больше одного дела: клип и двигают, и подрезают. Так же разделены и круги тех, о ком оно.
const BETWEEN: &str = " ";
/// Чем разделены те, о ком управление сразу: выделено несколько клипов, и ручка правит каждый.
const TOGETHER: &str = ",";
/// Между именами и теми, о ком они.
const ABOUT: char = '|';
/// Стоит вместо имён, пока их не назвали, а о ком управление, уже сказано.
const UNNAMED: &str = "?";

/// Отклик управления, которое доводит до ядра.
pub trait LeadsTo {
    /// `names` — имена языка: `clip.set_look`, `settings.set`. Первым — главное.
    #[must_use]
    fn leads_to(self, names: &[&str]) -> Self;

    /// Дальше окна не идёт: открывает, показывает или распоряжается тем, что отдано одному человеку. Говорят это там, где соседей назвали все разом.
    #[must_use]
    fn stays_here(self) -> Self;

    /// Управление — об этих: `clip:12`, как зовёт их язык.
    #[must_use]
    fn about<One: Display>(self, whom: impl IntoIterator<Item = One>) -> Self;
}

impl LeadsTo for Response {
    fn leads_to(self, names: &[&str]) -> Self {
        self.ctx.accesskit_node_builder(self.id, |node| {
            let about = said(node).about.to_owned();
            say(node, &names.join(BETWEEN), &about);
        });
        self
    }

    fn stays_here(self) -> Self {
        self.leads_to(&[])
    }

    fn about<One: Display>(self, whom: impl IntoIterator<Item = One>) -> Self {
        self.ctx
            .accesskit_node_builder(self.id, |node| add(node, &together(whom)));
        self
    }
}

/// Решает только человек за этим окном: программе такого не разрешают, и имени у этого нет.
pub const OWNER_ONLY: &[&str] = &[];

/// Дальше окна не идёт: вкладки, страницы, раскрытые разделы. То же, что [`LeadsTo::stays_here`], но для всего нарисованного сразу.
pub const STAYS_HERE: &[&str] = &[];

/// Управление берёт то, что под курсором времени: кого именно, станет ясно с нажатием.
pub const UNDER_PLAYHEAD: &str = "playhead";

/// Из названных рядом управление берёт одного: переход встаёт на один стык, сколько бы клипов ни выделили.
pub const ONE_OF_THEM: &str = "one";

/// Управление берёт каждого из названных, кто это примет: эффект ложится на все выделенные клипы. Кого обошло, о тех сказано словами.
pub const WHO_CAN: &str = "able";

/// Что уже сказано на узле.
struct Said<'a> {
    /// `None` — имён не называли.
    names: Option<&'a str>,
    about: &'a str,
}

fn said(node: &Node) -> Said<'_> {
    parse(node.author_id())
}

fn parse(author: Option<&str>) -> Said<'_> {
    let Some(author) = author else {
        return Said {
            names: None,
            about: "",
        };
    };
    let (names, about) = author.split_once(ABOUT).unwrap_or((author, ""));
    Said {
        names: (names != UNNAMED).then_some(names),
        about,
    }
}

fn say(node: &mut Node, names: &str, about: &str) {
    node.set_author_id(match about {
        "" => names.to_owned(),
        about => format!("{names}{ABOUT}{about}"),
    });
}

/// Дописывает круг дальше тех, что уже названы.
fn add(node: &mut Node, circle: &str) {
    if circle.is_empty() {
        return;
    }
    let Said { names, about } = said(node);
    let names = names.unwrap_or(UNNAMED).to_owned();
    let about = match about {
        "" => circle.to_owned(),
        nearer => format!("{nearer}{BETWEEN}{circle}"),
    };
    say(node, &names, &about);
}

fn together<One: Display>(whom: impl IntoIterator<Item = One>) -> String {
    let whom = whom.into_iter().map(|one| word(&one.to_string()));
    whom.collect::<Vec<_>>().join(TOGETHER)
}

/// Слово, в котором нет ни пробелов, ни знаков, какими здесь делят: вещь на полке человек зовёт как хочет.
pub fn word(name: &str) -> String {
    let is_mark = |letter: char| letter.is_whitespace() || [',', ABOUT].contains(&letter);
    name.replace(is_mark, "_")
}

/// Строят ли дерево в этом кадре.
pub fn is_tree_built(context: &egui::Context) -> bool {
    Mark::now(context).is_some()
}

/// Слушает ли кто-нибудь дерево. Без слушателя собирать длинный перечень тех, о ком управление, незачем.
pub fn is_heard(ui: &Ui) -> bool {
    is_tree_built(ui.ctx())
}

/// Рисует то, что всё вместе доводит до `names`: и сами управления, и меню, которые они открыли.
pub fn leading<Drawn>(ui: &mut Ui, names: &[&str], draw: impl FnOnce(&mut Ui) -> Drawn) -> Drawn {
    let onward = Onward::from_here(ui);
    let drawn = draw(ui);
    onward.each(ui, |node| {
        let Said { names: None, about } = said(node) else {
            return;
        };
        if !is_control(node) {
            return;
        }
        let about = about.to_owned();
        say(node, &names.join(BETWEEN), &about);
    });
    drawn
}

/// Управление ли это. Подпись тоже ловит мышь — её выделяют, подложка меню тоже, — но до ядра они не доводят.
fn is_control(node: &Node) -> bool {
    match node.role() {
        Role::Label | Role::ScrollBar | Role::Window => false,
        Role::Unknown | Role::GenericContainer => node.label().is_some_and(|own| !own.is_empty()),
        _ => true,
    }
}

/// Рисует то, что всё вместе об этих.
pub fn about<One: Display, Drawn>(
    ui: &mut Ui,
    whom: impl IntoIterator<Item = One>,
    draw: impl FnOnce(&mut Ui) -> Drawn,
) -> Drawn {
    let onward = Onward::from_here(ui);
    let drawn = draw(ui);
    onward.belongs_to(ui, whom);
    drawn
}

/// Рисует то, что стоит в этой панели. `section` — её вкладка или страница, как она подписана.
pub fn in_panel<Drawn>(
    ui: &mut Ui,
    (panel, section): (&'static str, Option<&'static str>),
    draw: impl FnOnce(&mut Ui) -> Drawn,
) -> Drawn {
    let place = iter::once_with(|| panel_word(panel, section));
    about(ui, place, draw)
}

fn panel_word(panel: &str, section: Option<&str>) -> String {
    let section = section.map(section_word);
    match section {
        Some(section) => format!("{PANEL}{panel}/{section}"),
        None => format!("{PANEL}{panel}"),
    }
}

/// Вкладка или страница одним словом: «Render cache» — `render_cache`.
pub fn section_word(label: &str) -> String {
    word(&label.to_lowercase())
}

/// Так начинается круг, который называет не предмет, а панель, где управление стоит.
const PANEL: &str = "panel:";

/// Вопрос поверх окна: пока на него не ответят, остального не нажать.
pub const QUESTION: &str = "panel:question";

/// Всё, что нарисуют дальше. Нужно там, где нарисованное не уложить в одно замыкание.
#[must_use]
pub struct Onward(Option<Mark>);

impl Onward {
    pub fn from_here(ui: &Ui) -> Self {
        Self(Mark::now(ui.ctx()))
    }

    /// Нарисованное с тех пор — об этих.
    pub fn belongs_to<One: Display>(self, ui: &Ui, whom: impl IntoIterator<Item = One>) {
        // Никто не слушает — и спрашивать, о ком, незачем.
        if self.0.is_some() {
            let circle = together(whom);
            self.each(ui, |node| add(node, &circle));
        }
    }

    fn each(self, ui: &Ui, write: impl FnMut(&mut Node)) {
        if let Some(before) = self.0 {
            before.each_new(ui.ctx(), write);
        }
    }
}

/// Имена из `author_id` узла.
pub fn named(author: &str) -> Vec<String> {
    let names = parse(Some(author)).names.unwrap_or_default();
    names.split_whitespace().map(str::to_owned).collect()
}

/// О ком управление, из `author_id` узла: круги от ближнего к дальнему.
pub fn circles(author: &str) -> Vec<Vec<String>> {
    let circles = parse(Some(author)).about.split(BETWEEN);
    let circles = circles.filter(|circle| !circle.is_empty() && !circle.starts_with(PANEL));
    let members = circles.map(|circle| circle.split(TOGETHER));
    members
        .map(|whom| whom.map(str::to_owned).collect())
        .collect()
}

/// В какой панели стоит управление, из `author_id` узла: `inspector/color`.
pub fn panel(author: &str) -> Option<&str> {
    let mut circles = parse(Some(author)).about.split(BETWEEN);
    circles.find_map(|circle| circle.strip_prefix(PANEL))
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Button, Context, RawInput};
    use std::cell::Cell;

    /// Что стоит на кнопке с этой подписью, если дерево слушают.
    fn author_of(label: &str, draw: impl FnMut(&mut Ui)) -> Option<String> {
        let context = Context::default();
        context.enable_accesskit();
        let mut drawn = context.run_ui(RawInput::default(), draw);
        drawn.textures_delta.clear();
        let tree = drawn.platform_output.accesskit_update.unwrap();
        let mut nodes = tree.nodes.iter().map(|(_, node)| node);
        let own = nodes.find(|node| node.label() == Some(label)).unwrap();
        own.author_id().map(str::to_owned)
    }

    fn told(label: &str, draw: impl FnMut(&mut Ui)) -> (Vec<String>, Vec<Vec<String>>) {
        let author = author_of(label, draw).unwrap_or_default();
        (named(&author), circles(&author))
    }

    #[test]
    fn a_near_name_is_stronger_and_circles_add_up() {
        let (names, circles) = told("Remove", |ui| {
            about(ui, ["track:1"], |ui| {
                leading(ui, &["clip.move"], |ui| {
                    about(ui, ["clip:2", "clip:3"], |ui| {
                        let button = ui.button("Remove").leads_to(&["effect.remove"]);
                        let _ = button.about(["effect:4"]);
                    });
                });
            });
        });
        assert_eq!(names, ["effect.remove"]);
        let whom: [&[&str]; 3] = [&["effect:4"], &["clip:2", "clip:3"], &["track:1"]];
        assert_eq!(circles, whom);
    }

    /// Круг назвали раньше имени — имя всё равно найдёт своё место, а сказанное «дальше окна не идёт» не затрут.
    #[test]
    fn a_name_comes_after_the_circle_just_as_well() {
        let draw = |ui: &mut Ui| {
            leading(ui, &["clip.move"], |ui| {
                about(ui, ["clip:2"], |ui| {
                    let _ = ui.button("Named from afar");
                    let _ = ui.button("Opens a menu").stays_here();
                });
            });
        };
        let whom = vec![vec!["clip:2".to_owned()]];
        let expected = (vec!["clip.move".to_owned()], whom.clone());
        assert_eq!(told("Named from afar", draw), expected);
        assert_eq!(told("Opens a menu", draw), (Vec::new(), whom));
    }

    #[test]
    fn a_name_of_a_person_is_one_word() {
        let draw = |ui: &mut Ui| {
            let _ = ui.add(Button::new("Wear")).about(["Мой, красный | стиль"]);
        };
        assert_eq!(told("Wear", draw).1, [["Мой__красный___стиль"]]);
    }

    /// Дерева никто не ждёт: о ком управление, окно даже не спрашивает.
    #[test]
    fn nobody_listens_and_nobody_is_asked() {
        let asked = Cell::new(0);
        let whom = || std::iter::once_with(|| asked.replace(asked.get() + 1));
        let context = Context::default();
        let mut drawn = context.run_ui(RawInput::default(), |ui| {
            about(ui, whom(), |ui| ui.button("Remove").about(whom()).clicked());
        });
        drawn.textures_delta.clear();
        assert_eq!(asked.get(), 0);
    }
}
