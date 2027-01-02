//! Работы, которых ждёт человек: чем заняты, сколько сделано и как остановить. Стоят в служебной полосе внизу окна.
//!
//! Место у них одно на все службы: слово служба называет в своём описании, а долю и остановку даёт ядро, и новой службе рисовать здесь нечего.
use super::strip_button::strip_button;
use crate::widgets::deadline::wake_after;
use crate::widgets::deed::LeadsTo as _;
use crate::{
    config::AppConfig,
    state::works::{AwaitedNumber, AwaitedWork, WorkStage},
    widgets::control::{Availability, ControlStyle},
};
use egui::{FontId, Id, Label, Popup, PopupCloseBehavior, Ui, UiBuilder, text::LayoutJob};

/// Рисует первую работу, а остальные — списком за кнопкой с их числом. Ответ — номер той, которую просят остановить.
pub fn show(row: &mut Ui, works: &[AwaitedWork], config: &AppConfig) -> Option<AwaitedNumber> {
    let layout = &config.layout.works;
    let (shown, young): (Vec<_>, Vec<_>) = works
        .iter()
        .partition(|own| own.age >= layout.appears_after);
    let soonest = young.iter().map(|own| layout.appears_after - own.age).min();
    if let Some(soonest) = soonest {
        // Само окно к этому мигу не проснётся: новостей о такой работе может и не быть.
        wake_after(row.ctx(), soonest);
    }
    let (first, others) = shown.split_first()?;
    // Имя у каждой своё: соседние надписи приходят и гаснут, и начатый на кнопке щелчок не должен достаться другой работе.
    let own = UiBuilder::new().id(Id::new(("awaited_work", first.number)));
    let first = row.scope_builder(own, |own| work(own, first, layout.width, config));
    let rest = (!others.is_empty()).then(|| list(row, others, config));
    first.inner.or(rest.flatten())
}

/// Слова и кнопка остановки. Уже останавливают — кнопки нет.
fn work(ui: &mut Ui, work: &AwaitedWork, width: f32, config: &AppConfig) -> Option<AwaitedNumber> {
    ui.spacing_mut().item_spacing.x = config.layout.works.gap;
    let words = words(work);
    let font = FontId::proportional(config.layout.pointing.button_text);
    let mut line = LayoutJob::simple_singleline(words.clone(), font, config.theme.text_primary);
    line.wrap.max_width = width;
    line.wrap.max_rows = 1;
    line.wrap.break_anywhere = true;
    let line = ui.painter().layout_job(line);
    let is_cut = line.elided;
    let shown = ui.add(Label::new(line));
    if is_cut {
        shown.on_hover_text(words);
    }
    if work.stage == WorkStage::Stopping {
        return None;
    }
    let names = ("Stop", format!("Stop: {}", work.doing));
    let style = ControlStyle::raised(&config.theme);
    let ready = Availability::enabled();
    let stop = strip_button(ui, (names.0, &names.1), style, ready, config)
        .leads_to(&["job.cancel", "cache.forget"]);
    stop.clicked().then_some(work.number)
}

fn list(row: &mut Ui, works: &[&AwaitedWork], config: &AppConfig) -> Option<AwaitedNumber> {
    let label = format!("+{}", works.len());
    let name = format!("{} more running", works.len());
    let style = ControlStyle::raised(&config.theme);
    let ready = Availability::enabled();
    let button = strip_button(row, (&label, &name), style, ready, config);
    let menu = Popup::menu(&button).close_behavior(PopupCloseBehavior::CloseOnClickOutside);
    let opened = menu.show(|ui| {
        let mut wish = None;
        for own in works {
            let line = ui.push_id(own.number, |ui| {
                ui.horizontal(|ui| work(ui, own, config.layout.works.width, config))
                    .inner
            });
            wish = wish.or(line.inner);
        }
        wish
    });
    opened.and_then(|opened| opened.inner)
}

fn words(work: &AwaitedWork) -> String {
    let doing = work.doing;
    match &work.stage {
        WorkStage::Waiting { behind: Some(name) } => {
            format!("{doing}: waiting for {name} to finish")
        }
        WorkStage::Waiting { behind: None } => format!("{doing}: waiting"),
        WorkStage::Underway { .. } if let Some(counted) = work.counted => {
            format!("{doing}: {} of {}", counted.over, counted.all)
        }
        WorkStage::Underway { share: Some(share) } => {
            // Сто процентов обещали бы, что уже готово.
            let percent = (share * 100.0).floor().clamp(0.0, 99.0);
            format!("{doing}: {percent}%")
        }
        WorkStage::Underway { share: None } => format!("{doing}…"),
        WorkStage::Paused => format!("{doing}: paused while you watch"),
        WorkStage::LacksRoom => format!("{doing}: waiting for space in the cache"),
        WorkStage::LacksMasks => format!("{doing}: waiting for masks to be ready"),
        WorkStage::Stopping => format!("{doing}: stopping…"),
    }
}
