//! Строки «что слушать»: одни и те же у движения под звук и у ручки, которую ведёт звук. Над ними —
//! полоска «что клип слышит»: по ней видно, почему он дрожит или стоит, и ручки крутят глядя на неё,
//! а не наугад.
use super::rows::{DragLifecycle, Home, NumberRowSpec, combo_row, explain, number_row};
use super::selection_view::PropertyValue;
use crate::model::knowledge::KnownProject;
use crate::{
    config::AppConfig,
    model::{
        ear::{Ear, EarParameter, EarSource, Hears, PitchBorders, PitchRange},
        media::MediaContentKey,
        project::{Clip, TrackKind},
        time::{TICKS_PER_SECOND, Time},
    },
    theme::shape::CONTROL_RADIUS,
    widgets::{control::Availability, menu::menu_marked_row, segmented::segmented},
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
/// Как часто ищут удары по всему клипу: спад удара длиннее, мимо не пройти.
const LOOK_STEP: Time = Time::from_ticks(TICKS_PER_SECOND / 25);
/// Больше взглядов не нужно и на часовом клипе: панель рисуется каждый кадр.
const MOST_LOOKS: i64 = 2_000;

pub(super) struct EarRows<'a> {
    pub(super) config: &'a AppConfig,
    pub(super) document: KnownProject<'a>,
    pub(super) borders: PitchBorders,
    pub(super) availability: Availability,
}

impl EarRows<'_> {
    /// Каким ухо было, пока его не трогали: туда возвращает сброс строки.
    fn usual(&self, ear: &Ear) -> Ear {
        Ear::new(ear.from, self.borders.of(PitchRange::Bass))
    }

    /// Чей звук слушать: всё или одна дорожка.
    pub(super) fn source(&self, ui: &mut Ui, ear: &Ear) -> Option<Ear> {
        let tracks = self.document.tracks().iter();
        let sounding = tracks.filter(|track| track.kind() == TrackKind::Audio);
        let mut sources = vec![(EarSource::Everything, "Everything")];
        sources.extend(sounding.map(|track| (EarSource::Track(track.id()), track.name())));
        let from = self.choice(ui, "Sound", &sources, ear.from)?;
        let mut changed = ear.clone();
        changed.from = from;
        Some(changed)
    }

    /// Готовые отрезки частот. Свой отрезок не отмечает ни одного.
    pub(super) fn pitch(&self, ui: &mut Ui, ear: &Ear) -> Option<Ear> {
        let ranges = PitchRange::ALL.map(|range| (Some(range), range.label()));
        let shown = ear.range(self.borders);
        let mut chosen = shown;
        ui.add_enabled_ui(self.availability.is_enabled(), |ui| {
            segmented(ui, &ranges, &mut chosen, self.config);
        });
        ui.add_space(4.0);
        let (low, high) = self.borders.of(chosen.filter(|_| chosen != shown)?);
        let mut changed = ear.clone();
        (changed.low, changed.high) = (low, high);
        Some(changed)
    }

    pub(super) fn reaction(&self, ui: &mut Ui, ear: &Ear) -> Option<Ear> {
        let reactions = Hears::ALL.map(|one| (one, one.label()));
        let hears = self.choice(ui, "React to", &reactions, ear.hears)?;
        let mut changed = ear.clone();
        changed.hears = hears;
        Some(changed)
    }

    pub(super) fn number(
        &self,
        ui: &mut Ui,
        ear: &Ear,
        parameter: EarParameter,
        drag: &mut DragLifecycle,
    ) -> Option<Ear> {
        let described = parameter.described();
        let home = Home::At(parameter.read(&self.usual(ear)));
        let spec = NumberRowSpec::of(described, home);
        let shown = PropertyValue::Single(parameter.read(ear));
        let left = ui.cursor().left();
        let row = number_row(ui, self.config, spec, shown, self.availability, drag);
        let middle = Pos2::new(left, row.key_slot.center().y);
        explain(ui, described.knob(), middle);
        let mut changed = ear.clone();
        parameter.write(&mut changed, row.value?);
        Some(changed)
    }

    fn choice<T: Copy + PartialEq>(
        &self,
        ui: &mut Ui,
        label: &'static str,
        choices: &[(T, &str)],
        current: T,
    ) -> Option<T> {
        let shown = choices.iter().find(|(value, _)| *value == current);
        // Дорожку удалили: слышно всё, что звучит.
        let shown = shown.or(choices.first()).map_or("", |(_, label)| label);
        let mut chosen = None;
        combo_row(ui, self.config, label, shown, self.availability, |menu| {
            for (value, label) in choices {
                let marked = *value == current;
                if menu_marked_row(menu, label, marked, self.config).clicked() && !marked {
                    chosen = Some(*value);
                }
            }
        });
        chosen
    }

    /// Отклик клипа на звук вокруг курсора. Вместо пустой полоски — причина, почему она пуста.
    pub(super) fn strip(&self, ui: &mut Ui, clip: &Clip, ear: &Ear, playhead: Time) {
        let theme = &self.config.theme;
        let size = Vec2::new(ui.available_width(), STRIP_HEIGHT);
        let (place, response) = ui.allocate_exact_size(size, Sense::hover());
        let trouble = trouble(clip, ear, |file| {
            self.document.knowledge().heard().knows(file)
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
            self.paint_response(&painter, place, clip, (ear, clip.local_time(playhead)));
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
        let theme = &self.config.theme;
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

/// Не отвечает ли клип на звук ни разу за всю свою длину.
fn is_silent(clip: &Clip, ear: &Ear) -> bool {
    let length = clip.duration().ticks();
    let step = LOOK_STEP.ticks().max(length / MOST_LOOKS);
    let mut looks = (0..=length / step).map(|index| Time::from_ticks(index * step));
    looks.all(|at| ear.level_at(at, 0) <= 0.0)
}

/// Почему клип пока ничего не слышит. `knows` — пробовали ли уже прослушать файл.
fn trouble(
    clip: &Clip,
    ear: &Ear,
    knows: impl Fn(MediaContentKey) -> bool,
) -> Option<&'static str> {
    let files = ear.tied().map(|tied| tied.files_within(clip.duration()));
    let files = files.unwrap_or_default();
    if files.is_empty() {
        return Some("Nothing sounds here. Pick another track");
    }
    if files.iter().any(|(_, is_heard)| *is_heard) {
        // Отрезок частот бывает тихим здесь, хоть в другом месте песни он гремит.
        return is_silent(clip, ear).then_some("Too quiet here. Try another range or Ignore below");
    }
    Some(if files.iter().any(|(file, _)| !knows(*file)) {
        "Listening to the sound\u{2026}"
    } else {
        "This sound cannot be read"
    })
}
