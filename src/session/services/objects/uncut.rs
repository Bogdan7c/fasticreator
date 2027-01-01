//! Разрезали ли клип, пока ради него искали.
//!
//! Путь ищут минуты, а левая половина разрезанного клипа остаётся под прежним номером: путь доехал бы до неё одной. Подрезать край — другое дело: это часто делают сразу после броска.
use crate::model::{ids::ClipId, project::Project, time::Time};

/// Клип, каким он был, когда о нём просили.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Uncut {
    clip: ClipId,
    end: Time,
    /// Самый новый клип проекта в тот миг: половина от разреза появится позже.
    newest: ClipId,
}

impl Uncut {
    /// `None` — такого клипа в открытом монтаже нет.
    pub fn of(document: &Project, clip: ClipId) -> Option<Self> {
        let own = document.clip(clip)?;
        let all = document.clips_everywhere().map(|own| own.id());
        Some(Self {
            clip,
            end: own.end(),
            newest: all.max_by_key(|own| own.value())?,
        })
    }

    /// Стал ли он с тех пор короче и стоит ли вплотную к нему его продолжение. Ищут во всех монтажах: входы сверяют по документу, каким он лежит.
    pub fn is_cut(&self, document: &Project) -> bool {
        let mut clips = document.clips_everywhere();
        let Some(own) = clips.find(|own| own.id() == self.clip) else {
            return false;
        };
        let is_rest = |other: &crate::model::project::Clip| {
            other.id().value() > self.newest.value()
                && other.start() == own.end()
                && other.content() == own.content()
        };
        own.end() < self.end && document.clips_everywhere().any(is_rest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        editor::{EditorCommand, EditorController},
        model::{
            project::{ClipEdge, ClipSpec, LinkPolicy, Place, TrackKind},
            time::TimeRange,
        },
        test_support::DirectEdits as _,
    };

    const SECOND: i64 = crate::model::time::TICKS_PER_SECOND;

    /// Разрез — разрез, даже если половину потом подрезали. А подрезка, даже вплотную к такому же старому клипу, — нет.
    #[test]
    fn a_trim_is_not_a_cut() {
        let at = |seconds: i64| Time::from_ticks(seconds * SECOND);
        let mut project = Project::new(Default::default());
        let track = project.add_track(TrackKind::Text, "T1");
        let mut title = |start, end| {
            let range = TimeRange::new(at(start), at(end)).unwrap();
            project
                .add_clip(track, ClipSpec::text("title", "Привет", range))
                .unwrap()
        };
        let (own, next) = (title(0, 6), title(6, 9));
        let uncut = Uncut::of(&project, own).unwrap();
        assert!(!uncut.is_cut(&project));
        let edited = |command| {
            let mut controller = EditorController::new(project.clone());
            controller.apply(Place::MAIN, command).unwrap();
            controller.document().clone()
        };
        let links = LinkPolicy::IgnoreLinks;
        let split = edited(EditorCommand::SplitClips {
            clips: vec![own],
            at: at(3),
            links,
        });
        assert!(uncut.is_cut(&split));
        let other = edited(EditorCommand::SplitClips {
            clips: vec![next],
            at: at(7),
            links,
        });
        assert!(!uncut.is_cut(&other), "разрезали соседа");
        let trimmed = edited(EditorCommand::TrimClip {
            clip: own,
            edge: ClipEdge::End,
            at: at(3),
        });
        assert!(!uncut.is_cut(&trimmed));
    }
}
