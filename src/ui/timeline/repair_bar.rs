//! Плашка под полоской предмета: насколько трекер уверен там, где стоит плеер, и как это
//! починить.
use super::{TimelineAction, clips::ClipsContext};
use crate::widgets::deed::LeadsTo as _;
use crate::{
    model::tracking::Trust,
    ui::inspector::{RepairWay, TrackRequest},
};
use egui::{
    Align2, CursorIcon, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo,
    WidgetType,
};

pub(super) const HEIGHT: f32 = 36.0;
const INSET: f32 = 4.0;
const MARGIN: f32 = 10.0;
const GAP: f32 = 4.0;
const BUTTON_MARGIN: f32 = 8.0;
const RADIUS: f32 = 4.0;
const FONT: f32 = 11.0;

/// Что плашка говорит о кадре под плеером.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RepairBar {
    /// Плеер стоит в стороне от клипа.
    Away,
    /// Починка уже ищет.
    Busy,
    /// `None` — этой части файла трекер не смотрел.
    At(Option<Trust>),
}

struct Choice {
    label: &'static str,
    hint: &'static str,
    way: RepairWay,
}

const fn choice(label: &'static str, hint: &'static str, way: RepairWay) -> Choice {
    Choice { label, hint, way }
}

const AGAIN: Choice = choice(
    "Track again",
    "Look for the object again on this part only",
    RepairWay::Track,
);
const FROM_HERE: Choice = choice(
    "Track from here",
    "Look for the object again from this frame to the end",
    RepairWay::Track,
);
const FURTHER: Choice = choice(
    "Track further",
    "Follow the object on the rest of the clip",
    RepairWay::Track,
);
const GLIDE: Choice = choice(
    "Glide across",
    "Move evenly between the good parts around",
    RepairWay::Glide,
);
const HIDE: Choice = choice(
    "Hide here",
    "Treat the object as hidden on this part",
    RepairWay::Hide,
);

const AGREE: Choice = choice(
    "Leave hidden",
    "The object is really out of sight here",
    RepairWay::Hide,
);

impl RepairBar {
    const fn text(self) -> &'static str {
        match self {
            Self::Away => "Move the playhead over the clip",
            Self::Busy => "Tracking this part…",
            Self::At(Some(Trust::Sure)) => "Tracked here",
            Self::At(Some(Trust::Doubtful)) => "Not sure here",
            Self::At(Some(Trust::Hidden)) => "Out of sight here",
            Self::At(None) => "Not tracked here",
        }
    }

    const fn choices(self) -> &'static [Choice] {
        match self {
            Self::Away | Self::Busy => &[],
            Self::At(None) => &[FURTHER],
            Self::At(Some(Trust::Sure)) => &[FROM_HERE],
            Self::At(Some(Trust::Doubtful)) => &[AGAIN, GLIDE, HIDE],
            Self::At(Some(Trust::Hidden)) => &[AGAIN, GLIDE, AGREE],
        }
    }

    /// Рисует плашку у плеера, не выпуская её за края дорожек.
    pub(super) fn show(
        self,
        ui: &Ui,
        ctx: ClipsContext<'_>,
        area: Rect,
        playhead_x: f32,
        actions: &mut Vec<TimelineAction>,
    ) {
        // Щелчок мимо кнопки не должен пройти на дорожки: он снял бы выделение, а с ним и поправку.
        ui.interact(area, ui.id().with("repair-bar"), Sense::click());
        let theme = &ctx.config.theme;
        let clips = ctx.frame.clips_at(area);
        let painter = ui.painter().with_clip_rect(clips.intersect(ui.clip_rect()));
        let font = FontId::proportional(FONT);
        let ink = match self {
            Self::At(Some(Trust::Doubtful)) => theme.accent,
            _ => theme.text_secondary,
        };
        let text = painter.layout_no_wrap(self.text().to_owned(), font.clone(), ink);
        let labels: Vec<_> = self
            .choices()
            .iter()
            .enumerate()
            .map(|(index, choice)| {
                // Первая кнопка — главная.
                let (fill, ink) = if index == 0 {
                    (theme.accent, theme.on_accent)
                } else {
                    (theme.surface_raised, theme.text_primary)
                };
                let label = painter.layout_no_wrap(choice.label.to_owned(), font.clone(), ink);
                (choice, fill, ink, label)
            })
            .collect();
        let buttons: f32 = labels
            .iter()
            .map(|(_, _, _, label)| label.size().x + BUTTON_MARGIN * 2.0 + GAP)
            .sum();
        let size = Vec2::new(
            text.size().x + MARGIN * 2.0 + buttons,
            area.height() - INSET * 2.0,
        );
        let left = (playhead_x + GAP)
            .min(clips.right() - size.x)
            .max(clips.left());
        let plate = Rect::from_min_size(Pos2::new(left, area.top() + INSET), size);
        painter.rect_filled(plate, RADIUS, theme.lane_bg);
        let border = Stroke::new(1.0, theme.border_control);
        painter.rect_stroke(plate, RADIUS, border, StrokeKind::Inside);
        let place = Align2::LEFT_CENTER.anchor_size(
            Pos2::new(plate.left() + MARGIN, plate.center().y),
            text.size(),
        );
        painter.galley(place.min, text, ink);
        let mut x = place.right() + MARGIN;
        for (choice, fill, ink, label) in labels {
            let size = Vec2::new(
                label.size().x + BUTTON_MARGIN * 2.0,
                plate.height() - GAP * 2.0,
            );
            let button = Rect::from_min_size(Pos2::new(x, plate.top() + GAP), size);
            x = button.right() + GAP;
            let id = ui.id().with(("repair-track", choice.label));
            let response = ui.interact(button.intersect(clips), id, Sense::click());
            response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, choice.label));
            let response = response.leads_to(&["tracking.mend"]);
            painter.rect_filled(button, RADIUS, fill);
            let place = Align2::CENTER_CENTER.anchor_size(button.center(), label.size());
            painter.galley(place.min, label, ink);
            let response = response
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(choice.hint);
            if response.clicked() {
                actions.push(TimelineAction::Track(TrackRequest::Repair(choice.way)));
            }
        }
    }
}
