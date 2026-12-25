//! Ручки движения под звук. Над ними — полоска «что клип слышит»: по ней видно, почему он дрожит или
//! стоит, и ручки крутят глядя на неё, а не наугад.
use super::knobs::{Panel, details_open};
use crate::{
    model::{
        ear::{Ear, EarParameter, EarSource, Hears, PitchRange},
        media::MediaContentKey,
        motion::{Cycle, CycleKind, MotionKind, MotionParameter, Subject, TextUnit},
        project::{Clip, TrackKind},
        time::{TICKS_PER_SECOND, Time},
    },
    theme::shape::CONTROL_RADIUS,
    widgets::segmented::segmented,
};
use egui::{
    Align2, FontId, Painter, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, WidgetInfo,
    WidgetType,
};

/// Высота полоски «что клип слышит».
const STRIP_HEIGHT: f32 = 34.0;
/// Сколько секунд видно на полоске: курсор стоит посередине.
const STRIP_SPAN: Time = Time::from_ticks(TICKS_PER_SECOND * 4);
/// Через столько точек экрана полоска спрашивает уровень.
const STRIP_STEP: f32 = 2.0;

impl Panel<'_, '_, '_, '_> {
    pub(super) fn sound(&mut self, ui: &mut Ui, cycle: &Cycle, ear: &Ear) {
        if let Some(clip) = self.rows.selection.single_clip() {
            self.strip(ui, clip, ear);
        }
        self.source(ui, ear);
        let borders = self.rows.panel.sound.borders;
        let ranges = PitchRange::ALL.map(|range| (Some(range), range.label()));
        let shown = ear.range(borders);
        let mut chosen = shown;
        segmented(ui, &ranges, &mut chosen, self.rows.config);
        if let Some(range) = chosen.filter(|_| chosen != shown) {
            self.change_ear(|ear| (ear.low, ear.high) = borders.of(range));
        }
        ui.add_space(4.0);
        let kinds = CycleKind::ALL.map(|kind| (kind, kind.label()));
        let kinds: Vec<_> = kinds
            .into_iter()
            .filter(|(kind, _)| {
                MotionKind::Cycle(Cycle::new(*kind, self.subject)).suits(self.subject)
            })
            .collect();
        if kinds.len() > 1
            && let Some(kind) = self.choice(ui, "Movement", &kinds, Some(cycle.kind))
        {
            self.rows.change(self.index, |known| {
                if let MotionKind::Cycle(cycle) = known {
                    cycle.kind = kind;
                }
            });
        }
        self.number(ui, MotionParameter::Strength);
        self.ear_number(ui, ear, EarParameter::Fade);
        if self.subject == Subject::Letters {
            self.unit(ui, cycle.unit);
        }
        if !details_open(ui, self.rows) {
            return;
        }
        let reactions = Hears::ALL.map(|one| (one, one.label()));
        if let Some(hears) = self.choice(ui, "React to", &reactions, Some(ear.hears)) {
            self.change_ear(|ear| ear.hears = hears);
        }
        for parameter in [
            EarParameter::Quiet,
            EarParameter::Low,
            EarParameter::High,
            EarParameter::Delay,
        ] {
            self.ear_number(ui, ear, parameter);
        }
        if self.subject == Subject::Letters && cycle.unit != TextUnit::Whole {
            self.ear_number(ui, ear, EarParameter::Spread);
        }
        if cycle.kind == CycleKind::Shake {
            self.number(ui, MotionParameter::Period);
        }
        if self.subject == Subject::Picture && self.kind.may_bare_edges() {
            self.edges(ui, cycle.edges);
        }
    }

    /// Чей звук слушать: всё или одна дорожка.
    fn source(&mut self, ui: &mut Ui, ear: &Ear) {
        let tracks = self.rows.selection.document().tracks().iter();
        let sounding = tracks.filter(|track| track.kind() == TrackKind::Audio);
        let mut sources = vec![(EarSource::Everything, "Everything")];
        sources.extend(sounding.map(|track| (EarSource::Track(track.id()), track.name())));
        if let Some(from) = self.choice(ui, "Sound", &sources, Some(ear.from)) {
            self.change_ear(|ear| ear.from = from);
        }
    }

    fn ear_number(&mut self, ui: &mut Ui, ear: &Ear, parameter: EarParameter) {
        let usual = self.usual.as_ref().and_then(MotionKind::ear);
        let home = usual.map(|usual| parameter.read(usual));
        let write =
            |kind: &mut MotionKind, value| change_ear_of(kind, |ear| parameter.write(ear, value));
        let value = parameter.read(ear);
        self.described_number(ui, parameter.described(), (value, home), write);
    }

    fn change_ear(&mut self, change: impl Fn(&mut Ear)) {
        self.rows
            .change(self.index, |kind| change_ear_of(kind, &change));
    }

    /// Отклик клипа на звук вокруг курсора. Вместо пустой полоски — причина, почему она пуста.
    fn strip(&self, ui: &mut Ui, clip: &Clip, ear: &Ear) {
        let theme = &self.rows.config.theme;
        let size = Vec2::new(ui.available_width(), STRIP_HEIGHT);
        let (place, response) = ui.allocate_exact_size(size, Sense::hover());
        let trouble = trouble(clip, ear, |file| {
            self.rows.selection.document().heard().knows(file)
        });
        let told = trouble.unwrap_or("What this clip hears");
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Other, true, told));
        let painter = ui.painter().with_clip_rect(place.intersect(ui.clip_rect()));
        painter.rect_filled(place, CONTROL_RADIUS, theme.field_bg);
        if let Some(trouble) = trouble {
            painter.text(
                place.center(),
                Align2::CENTER_CENTER,
                trouble,
                FontId::proportional(11.0),
                theme.text_secondary,
            );
        } else {
            let now = clip.local_time(self.rows.selection.playhead());
            self.paint_response(&painter, place, clip, (ear, now));
            response.on_hover_text(
                "How far the sound pushes this clip around the playhead. Flat between the beats is what you want",
            );
        }
        let edge = Stroke::new(1.0, theme.field_border);
        ui.painter()
            .rect_stroke(place, CONTROL_RADIUS, edge, StrokeKind::Inside);
        ui.add_space(4.0);
    }

    fn paint_response(
        &self,
        painter: &Painter,
        place: Rect,
        clip: &Clip,
        (ear, now): (&Ear, Time),
    ) {
        let theme = &self.rows.config.theme;
        let inner = place.shrink2(Vec2::new(0.0, 4.0));
        let moment = |x: f32| {
            let share = f64::from((x - place.left()) / place.width() - 0.5);
            Time::from_ticks(now.ticks() + (share * STRIP_SPAN.ticks() as f64) as i64)
        };
        let count = (place.width() / STRIP_STEP) as usize;
        for index in 0..=count {
            let x = place.left() + index as f32 * STRIP_STEP;
            let at = moment(x);
            if at < Time::ZERO || at > clip.duration() {
                continue;
            }
            let top = inner.bottom() - ear.level_at(at, 0) * inner.height();
            let line = [Pos2::new(x, inner.bottom() + 1.0), Pos2::new(x, top)];
            painter.add(Shape::line_segment(
                line,
                Stroke::new(1.0, theme.text_secondary),
            ));
        }
        let middle = [place.center_top(), place.center_bottom()];
        painter.add(Shape::line_segment(middle, Stroke::new(1.0, theme.accent)));
    }
}

fn change_ear_of(kind: &mut MotionKind, change: impl Fn(&mut Ear)) {
    if let MotionKind::Cycle(Cycle { ear: Some(ear), .. }) = kind {
        change(ear);
    }
}

/// Почему клип пока ничего не слышит. `knows` — пробовали ли уже прослушать файл.
fn trouble(
    clip: &Clip,
    ear: &Ear,
    knows: impl Fn(MediaContentKey) -> bool,
) -> Option<&'static str> {
    let files = ear
        .tied()
        .map(|tied| tied.files_within(clip.duration()))
        .unwrap_or_default();
    if files.is_empty() {
        return Some("Nothing sounds here. Pick another track");
    }
    if files.iter().any(|(_, is_heard)| *is_heard) {
        return None;
    }
    Some(if files.iter().any(|(file, _)| !knows(*file)) {
        "Listening to the sound\u{2026}"
    } else {
        "This sound cannot be read"
    })
}
