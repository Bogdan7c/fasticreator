//! Правка вырезанного предмета руками: что показать инструменту и куда положить готовый мазок.
use super::EditorApp;
use crate::{
    editor::{EditorAction, EditorCommand},
    engine::{to_media_time, to_project_time},
    model::{
        ids::{ClipId, MaskId},
        mask::{FixStroke, MaskObject, SeenCells},
        project::{MaskEdit, PictureSpot},
        time::{Time, TimeRange},
    },
    state::{
        object_fix::{FixScene, FixTool},
        player::TransportAction,
    },
};
use media_engine::{
    cutouts::{outline_of, tidied},
    timeline::Takes,
};

const NOT_READY: &str = "Wait until this frame is cut out, then fix it.";
/// Текст нового титра: его сразу заменяют своим. Буквы подогнаны под его ширину, поэтому он длинный: обычное слово
/// встанет на его место в одну строку, а края видны по обе стороны предмета.
const NEW_TITLE: &str = "YOUR TITLE";
/// Один щелчок колеса меняет кисть на такую долю её ширины.
const BRUSH_STEP: f32 = 0.12;

/// Для какого кадра и какой маски посчитана линия.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct SceneKey {
    mask: MaskId,
    moment: Time,
    /// Сколько кадров масок уже готово: линия растёт вместе с ними.
    edition: u64,
    object: MaskObject,
}

/// Маска под инструментом.
struct Subject {
    clip: ClipId,
    mask: MaskId,
    object: MaskObject,
    takes: Takes,
}

impl EditorApp {
    /// Раз в кадр: готовит инструменту картину и забирает готовые мазки.
    pub(super) fn follow_object_fixes(&mut self) {
        let is_in_hand = self.state.mask_tool.fixing.tool().is_some();
        // Без инструмента и без правок показывать нечего, а плёнка с диска стоит времени.
        let is_useful = |subject: &Subject| is_in_hand || !subject.object.fixes.is_empty();
        let Some(subject) = self.fix_subject().filter(is_useful) else {
            self.objects.fix_scene = None;
            self.state.mask_tool.fixing.scene = FixScene::default();
            return;
        };
        let steps = self.state.mask_tool.fixing.take_steps();
        if steps != 0.0 {
            let mut settings = self.workspace.settings().object_masks.clone();
            settings.brush = settings.brush() * (1.0 + BRUSH_STEP).powf(steps);
            settings.brush = settings.brush();
            self.workspace.set_object_masks(settings);
        }
        let settings = &self.workspace.settings().object_masks;
        // У кисти в настройках вся ширина и проценты, а мазок меряется от середины.
        let (reach, snap) = (settings.brush() / 200.0, settings.snapping() / 100.0);
        let at = self.shown_moment();
        let spot =
            self.controller
                .document()
                .own_picture(subject.clip, at, self.controller.knowledge());
        let fixing = &mut self.state.mask_tool.fixing;
        fixing.scene.reach = reach;
        fixing.scene.snap = snap;
        fixing.scene.spot.clone_from(&spot);
        let Some(spot) = spot else {
            return;
        };
        self.outline_subject(&subject, &spot);
        let done = self.state.mask_tool.fixing.take_done();
        if !done.is_empty() {
            self.fix_object(subject, &spot, done);
        }
    }

    /// `None` — открыта не маска-предмет.
    fn fix_subject(&self) -> Option<Subject> {
        let mask = self.state.mask_tool.edited()?;
        let document = self.controller.document();
        let clip = document.sole_subject(self.state.selection().clips())?;
        let object = clip.mask(mask)?.object()?.clone();
        let mut takes = self.cutouts_of(clip.id()).into_iter();
        let (_, takes) = takes.find(|(known, _)| *known == mask)?;
        Some(Subject {
            clip: clip.id(),
            mask,
            object,
            takes,
        })
    }

    fn outline_subject(&mut self, subject: &Subject, spot: &PictureSpot) {
        let key = SceneKey {
            mask: subject.mask,
            moment: spot.moment,
            edition: self.playback.cutouts().edition(),
            object: subject.object.clone(),
        };
        if self.objects.fix_scene.as_ref() == Some(&key) {
            return;
        }
        let moment = to_media_time(spot.moment);
        let is_moved = |known: &SceneKey| known.moment != key.moment || known.mask != key.mask;
        let is_moved = self.objects.fix_scene.as_ref().is_none_or(is_moved);
        let fixing = &mut self.state.mask_tool.fixing;
        let is_ready = self
            .playback
            .cutouts()
            .is_up_to_date(&subject.takes, moment);
        if is_moved || is_ready {
            fixing.pending.clear();
        }
        // Линию под рукой не меняем: край вырвался бы из пальцев.
        if fixing.pull().is_some() {
            return;
        }
        let seen = self.playback.cutouts().edge_at(&subject.takes, moment);
        let shown = seen.as_ref().and_then(|seen| {
            let [start, end] = [seen.seen.start, seen.seen.end].map(to_project_time);
            TimeRange::new(start, end).ok()
        });
        // Пока кадр не посчитан, известен только сам момент.
        let fixes = &subject.object.fixes;
        let start = shown.map_or(spot.moment, TimeRange::start);
        let is_before = |at: Time| at < start;
        let is_here = |at: Time| shown.map_or(at == spot.moment, |shown| shown.contains(at));
        fixing.scene.fix = fixes.iter().position(|fix| is_here(fix.at));
        fixing.scene.fixes_around = (
            fixes
                .iter()
                .rposition(|fix| is_before(fix.at) && !is_here(fix.at)),
            fixes
                .iter()
                .position(|fix| !is_before(fix.at) && !is_here(fix.at)),
        );
        fixing.scene.outline =
            seen.map_or_else(Vec::new, |seen| outline_of(&tidied(&seen.silhouette())));
        self.objects.fix_scene = Some(key);
    }

    fn fix_object(&mut self, subject: Subject, spot: &PictureSpot, strokes: Vec<FixStroke>) {
        let Subject {
            clip,
            mask,
            mut object,
            takes,
        } = subject;
        let moment = to_media_time(spot.moment);
        let shape = self.playback.cutouts().shape_at(&takes, moment);
        let known = shape.and_then(|shape| {
            let seen = [shape.seen.start, shape.seen.end].map(to_project_time);
            let seen = TimeRange::new(seen[0], seen[1]).ok()?;
            Some((seen, SeenCells::new(shape.side, shape.shares)?))
        });
        let Some((seen, shape)) = known else {
            self.state.notify(NOT_READY);
            return;
        };
        for stroke in &strokes {
            object.add_stroke(seen, shape.clone(), stroke.clone());
        }
        self.state.mask_tool.fixing.pending.extend(strokes);
        self.set_object(clip, mask, object);
    }

    fn set_object(&mut self, clip: ClipId, mask: MaskId, object: MaskObject) {
        let edit = MaskEdit::Object { mask, object };
        let command = EditorCommand::EditClipMask { clip, edit };
        self.apply_actions(vec![EditorAction::Command(command)]);
    }

    /// Титр встаёт за предмет и сразу выделен: его текст уже в инспекторе.
    pub(super) fn put_title_behind(&mut self, mask: MaskId) {
        let document = self.controller.document();
        let selected = document.sole_subject(self.state.selection().clips());
        let Some(clip) = selected.map(|clip| clip.id()) else {
            return;
        };
        self.state.mask_tool.close();
        let text = NEW_TITLE.to_owned();
        let command = EditorCommand::PutTitleBehind { clip, mask, text };
        self.apply_actions(vec![EditorAction::Command(command)]);
    }

    pub(super) fn take_fix_tool(&mut self, tool: Option<FixTool>) {
        self.state.mask_tool.fixing.take(tool);
    }

    pub(super) fn set_fix_brush(&mut self, percent: f32) {
        let mut settings = self.workspace.settings().object_masks.clone();
        settings.brush = percent;
        self.workspace.set_object_masks(settings);
    }

    pub(super) fn set_edge_snapping(&mut self, percent: f32) {
        let mut settings = self.workspace.settings().object_masks.clone();
        settings.snapping = percent;
        self.workspace.set_object_masks(settings);
    }

    /// Ставит плеер на кадр, который поправляли.
    pub(super) fn go_to_object_fix(&mut self, mask: MaskId, number: usize) {
        let document = self.controller.document();
        let clip = document.sole_subject(self.state.selection().clips());
        let place = clip.and_then(|clip| {
            let fix = clip.mask(mask)?.object()?.fixes.get(number)?;
            let rate = document.settings().frame_rate();
            // Кадр файла мог начаться посреди кадра монтажа: тогда его видно со следующего.
            let shown = clip.timeline_time_of(fix.at);
            let start = rate.frame_start_at(shown);
            let next = Time::from_ticks(start.ticks() + rate.frame_duration().ticks());
            let at = if start < shown {
                rate.nearest_frame_start(next)
            } else {
                start
            };
            clip.timeline().contains(at).then_some(at)
        });
        match place {
            Some(at) => self.apply_transport_action(TransportAction::Seek(at)),
            None => self
                .state
                .notify("This fix is on a part of the file that the clip does not show."),
        }
    }

    pub(super) fn remove_object_fix(&mut self, mask: MaskId, number: usize) {
        let document = self.controller.document();
        let Some(clip) = document.sole_subject(self.state.selection().clips()) else {
            return;
        };
        let known = clip.mask(mask).and_then(|mask| mask.object());
        let Some(mut object) = known.cloned().filter(|it| number < it.fixes.len()) else {
            return;
        };
        let clip = clip.id();
        object.fixes.remove(number);
        self.state.mask_tool.fixing.pending.clear();
        self.set_object(clip, mask, object);
    }
}

#[cfg(test)]
#[path = "object_fix_tests.rs"]
mod tests;
