//! Список профилей цвета: он одинаков в инспекторе и в меню карточки библиотеки.
use crate::config::AppConfig;
use crate::model::ids::MediaId;
use crate::model::project::Project;
use crate::model::source_color::SourceColor;
use crate::widgets::deed::LeadsTo as _;
use crate::widgets::menu::{menu_marked_row, menu_row, menu_separator};
use color::Profile;
use egui::Ui;

/// Каким файлам назначить профиль.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColorChoice {
    pub sources: Vec<MediaId>,
    pub color: SourceColor,
}

/// Общий профиль файлов; `None` — у них разные.
pub(crate) fn common_color(document: &Project, sources: &[MediaId]) -> Option<SourceColor> {
    let mut colors = sources
        .iter()
        .filter_map(|media| document.media_source(*media))
        .map(|source| source.color());
    let first = colors.next()?;
    colors.all(|color| color == first).then_some(first)
}

/// Рисует строки списка для файлов `sources` и возвращает выбор.
pub(crate) fn show_choices(
    menu: &mut Ui,
    config: &AppConfig,
    document: &Project,
    sources: &[MediaId],
) -> Option<ColorChoice> {
    let current = common_color(document, sources);
    let mut chosen = None;
    if let Some(color) = current {
        let folder = folder_of(document, sources);
        let others = folder.iter().filter(|media| {
            let source = document.media_source(**media);
            source.is_some_and(|source| source.color() != color)
        });
        // Одинаковой съёмке одного дня профиль назначают один раз, а не каждому файлу.
        if others.count() > 0 {
            let label = format!("Use for {} files in folder", folder.len());
            if menu_row(menu, &label, config)
                .leads_to(&["media.set_color"])
                .clicked()
            {
                chosen = Some(ColorChoice {
                    sources: folder,
                    color,
                });
            }
            menu_separator(menu, config);
        }
    }
    let finished = |profile: &Profile| !profile.is_log();
    let groups = [
        vec![SourceColor::AsRecorded],
        profiles(finished),
        profiles(|profile| profile.is_log()),
    ];
    for (index, group) in groups.into_iter().enumerate() {
        if index > 0 {
            menu_separator(menu, config);
        }
        for color in group {
            let is_current = current == Some(color);
            if menu_marked_row(menu, color.label(), is_current, config)
                .leads_to(&["media.set_color"])
                .clicked()
            {
                let sources = sources.to_vec();
                chosen = Some(ColorChoice { sources, color });
            }
        }
    }
    chosen
}

fn profiles(wanted: impl Fn(&Profile) -> bool) -> Vec<SourceColor> {
    let all = Profile::ALL.into_iter().filter(wanted);
    all.map(SourceColor::Profile).collect()
}

/// Все файлы из папок, где лежат выбранные.
fn folder_of(document: &Project, sources: &[MediaId]) -> Vec<MediaId> {
    let mut found = Vec::new();
    for media in sources {
        for neighbour in document.sources_in_same_folder(*media) {
            if !found.contains(&neighbour) {
                found.push(neighbour);
            }
        }
    }
    found
}
