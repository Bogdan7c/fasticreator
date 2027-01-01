//! Состав отчёта до записи: что в нём будет, сколько он займёт и чего по нему не сказать. Галочку с чувствительного человек
//! ставит сам.
use super::{CARD_PADDING, DiagnosticsAction, words};
use crate::widgets::deed::LeadsTo as _;
use crate::{
    black_box::{FragmentId, ReportDraft, words::is_personal},
    config::AppConfig,
    theme::{fonts, shape::CONTROL_RADIUS},
    ui::settings::rows::ticked,
    widgets::{
        button::{ButtonLook, labelled_button},
        control::Availability,
    },
};
use egui::{Align, Id, RichText, Ui};
use recorder::{Choice, Item, Limit, Missing, Total};

/// Пояснение стоит под подписью куска, а не под его галочкой.
const REVEALS_INSET: f32 = 20.0;

/// Чем занят отчёт в этом кадре.
#[derive(Debug, Clone, Default)]
pub enum ReportView {
    /// О нём никто не просил.
    #[default]
    None,
    Preparing(FragmentId),
    Choosing(Box<Composition>),
    Saving(FragmentId),
}

impl ReportView {
    pub fn is_about(&self, incident: FragmentId) -> bool {
        match self {
            Self::None => false,
            Self::Preparing(own) | Self::Saving(own) => *own == incident,
            Self::Choosing(composition) => composition.incident == incident,
        }
    }

    pub const fn is_busy(&self) -> bool {
        matches!(self, Self::Preparing(_) | Self::Saving(_))
    }
}

/// Состав, каким его показывают.
#[derive(Debug, Clone)]
pub struct Composition {
    pub incident: FragmentId,
    /// Каждый кусок и то, как его зовут здесь: снятое названо именем клипа, хотя в самом отчёте имени нет.
    pub items: Vec<(String, Item)>,
    pub total: Total,
    pub limit_bytes: u64,
    pub missing: Vec<Missing>,
    pub limits: Vec<Limit>,
}

impl From<&ReportDraft> for Composition {
    fn from(draft: &ReportDraft) -> Self {
        Self {
            incident: draft.incident(),
            items: draft
                .items()
                .map(|item| {
                    let title = words::item_title(item, draft.taken_from(item.id));
                    (title, item.clone())
                })
                .collect(),
            total: draft.total(),
            limit_bytes: draft.limit_bytes(),
            missing: draft.missing().to_vec(),
            limits: draft.limits(),
        }
    }
}

pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    report: &ReportView,
    asked: &mut Vec<DiagnosticsAction>,
) {
    let theme = &config.theme;
    let frame = egui::Frame::new()
        .fill(theme.card_bg)
        .stroke(egui::Stroke::new(1.0, theme.panel_edge))
        .corner_radius(CONTROL_RADIUS)
        .inner_margin(CARD_PADDING);
    let shown = frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        match report {
            ReportView::None => {}
            ReportView::Preparing(_) => {
                ui.colored_label(theme.text_secondary, "Preparing the report\u{2026}");
            }
            ReportView::Saving(_) => {
                ui.colored_label(theme.text_secondary, "Saving the report\u{2026}");
            }
            ReportView::Choosing(composition) => choosing(ui, config, composition, asked),
        }
    });
    // Состав длиннее строки, под которой он раскрылся: один раз страница сама подводит его под глаза.
    if let ReportView::Choosing(composition) = report {
        let seen = Id::new("settings_diagnostics_report_seen");
        let own = Some((composition.incident, composition.items.len()));
        let is_new = ui.data_mut(|kept| {
            let last = kept.get_temp_mut_or_default::<Option<(FragmentId, usize)>>(seen);
            std::mem::replace(last, own) != own
        });
        if is_new {
            shown.response.scroll_to_me(Some(Align::Min));
        }
    }
}

fn choosing(
    ui: &mut Ui,
    config: &AppConfig,
    composition: &Composition,
    asked: &mut Vec<DiagnosticsAction>,
) {
    let theme = &config.theme;
    ui.label(fonts::strong(
        "What goes into the report",
        13.0,
        theme.text_primary,
    ));
    ui.colored_label(theme.text_secondary, words::REPORT_PROMISE);
    ui.add_space(4.0);
    let is_guarded =
        |(_, item): &&(String, Item)| item.sensitivity.iter().any(|own| is_personal(*own));
    let (guarded, plain): (Vec<_>, Vec<_>) = composition.items.iter().partition(is_guarded);
    plain.iter().for_each(|item| piece(ui, config, item, asked));
    if !guarded.is_empty() {
        ui.add_space(6.0);
        ui.colored_label(theme.text_primary, "Shows something of your work or files");
        guarded
            .iter()
            .for_each(|item| piece(ui, config, item, asked));
    }
    ui.add_space(6.0);
    details(ui, config, "Not in this report", || {
        let missing = composition.missing.iter();
        missing.map(words::missing).collect()
    });
    details(ui, config, "What it cannot tell", || {
        let limits = composition.limits.iter();
        limits.map(crate::black_box::words::limit).collect()
    });
    ui.add_space(6.0);
    let is_too_large = composition.total.bytes > composition.limit_bytes;
    let size = words::report_size(composition.total, composition.limit_bytes);
    let color = if is_too_large {
        theme.accent
    } else {
        theme.text_secondary
    };
    ui.colored_label(color, size);
    ui.horizontal(|line| {
        let ready = if is_too_large {
            Availability::disabled("Too large: leave something out")
        } else {
            Availability::enabled()
        };
        let look = ButtonLook::Accent;
        if labelled_button(
            line,
            None,
            "Choose where to save\u{2026}",
            look,
            ready,
            config,
        )
        .leads_to(&["diagnostics.save_report"])
        .clicked()
        {
            asked.push(DiagnosticsAction::ChooseReportPlace);
        }
        let ready = Availability::enabled();
        if labelled_button(line, None, "Cancel", ButtonLook::Raised, ready, config)
            .stays_here()
            .clicked()
        {
            asked.push(DiagnosticsAction::DropReport);
        }
    });
}

fn piece(
    ui: &mut Ui,
    config: &AppConfig,
    (title, item): &(String, Item),
    asked: &mut Vec<DiagnosticsAction>,
) {
    ui.horizontal(|line| {
        if ticked(line, config, title, item.is_included) {
            let choice = if item.is_included {
                Choice::Exclude
            } else {
                Choice::Include
            };
            asked.push(DiagnosticsAction::ChoosePiece(item.id, choice));
        }
        line.colored_label(config.theme.text_secondary, words::item_size(item));
    });
    if let Some(shown) = words::item_reveals(item) {
        ui.horizontal(|line| {
            line.add_space(REVEALS_INSET);
            // В столбце длинная фраза переносится, а не раздвигает окно.
            line.vertical(|text| text.colored_label(config.theme.text_secondary, shown));
        });
    }
}

/// Список, который раскрывают щелчком: читать его нужно не каждому.
fn details(ui: &mut Ui, config: &AppConfig, title: &str, lines: impl FnOnce() -> Vec<String>) {
    let lines = lines();
    if lines.is_empty() {
        return;
    }
    let title =
        RichText::new(format!("{title} ({})", lines.len())).color(config.theme.text_primary);
    ui.collapsing(title, |ui| {
        for line in lines {
            ui.colored_label(config.theme.text_secondary, line);
        }
    });
}
