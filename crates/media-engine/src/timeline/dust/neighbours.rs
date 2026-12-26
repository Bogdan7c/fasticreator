//! Клипы, с которыми встречаются частицы: на кого садятся, за кого уходят, с кого летят.
//!
//! Силуэт клипа живёт в видеопамяти под своим отпечатком. Отпечаток спрашивают у каждого момента отдельно, поэтому
//! неподвижному титру хватает одного силуэта на весь клип, а досчитанная маска сама просит пересчитать расчёт.
use super::super::VisualTrack;
use crate::{fingerprint::Fingerprint, stacks::Printer, time::MediaTime};
use std::{collections::HashMap, time::Instant};

/// Клипы вокруг частиц. Каждый набор — дорожки снизу вверх; пусто — таких нет.
#[derive(Clone, Debug, Default)]
pub struct DustNeighbours {
    /// Картинка каждой частицы.
    pub picture: Vec<VisualTrack>,
    /// На кого частицы садятся.
    pub lands_on: Vec<VisualTrack>,
    /// Кто закрывает собой дальние частицы.
    pub hides: Vec<VisualTrack>,
    /// С чьей картинки они летят.
    pub born_on: Vec<VisualTrack>,
}

impl DustNeighbours {
    pub(crate) fn all(&self) -> impl Iterator<Item = &VisualTrack> {
        let sets = [&self.picture, &self.lands_on, &self.hides, &self.born_on];
        sets.into_iter().flatten()
    }

    pub(crate) fn seen_as(&self, role: SightRole) -> &[VisualTrack] {
        match role {
            SightRole::Obstacle => &self.lands_on,
            SightRole::Birthplace => &self.born_on,
        }
    }
}

/// Зачем расчёту силуэт.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum SightRole {
    Obstacle,
    Birthplace,
}

/// Силуэт, который нужен шагу.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Sight {
    pub(crate) print: u64,
    pub(crate) role: SightRole,
    /// Момент монтажа, в который его видно таким.
    pub(crate) at: MediaTime,
}

/// Встреча облака с соседями на одном шаге.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DustMeeting {
    /// Моменты монтажа на двух границах тридцатых долей секунды вокруг шага: между ними силуэт ведут по прямой.
    pub from: MediaTime,
    pub to: MediaTime,
    /// Куда в кадре попадает точка облака `(x, y)`: `[a, b, c, d, e, f]` значит `(a·x + b·y + e, c·x + d·y + f)`.
    pub laid: [f64; 6],
    pub landing: DustLanding,
}

/// Что бывает, когда частица касается предмета.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DustLanding {
    pub kind: LandingKind,
    /// Где в толще облака стоит предмет, в пикселях: с минусом — ближе к зрителю.
    pub stands_at: f64,
    /// Частицы не дальше этого от него в глубину его касаются.
    pub reach: f64,
    /// Доля скорости, с которой частица отскакивает.
    pub bounce: f64,
    /// Доля от нуля до единицы: тормозит вдоль края и держит на склоне.
    pub grip: f64,
    /// Какую долю своей скорости край отдаёт частице.
    pub push: f64,
    /// Сколько секунд частица тает и сколько лежит.
    pub melts: f64,
    pub stays: f64,
    /// На сколько пикселей севшие рассыпаны поперёк края.
    pub heap: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LandingKind {
    Melts,
    Stays,
    Bounces,
}

/// Как часто переспрашивают про маску, которую ещё считают.
const ASK_AGAIN: std::time::Duration = std::time::Duration::from_millis(400);

/// Уже известные отпечатки силуэтов.
#[derive(Debug, Default)]
pub(super) struct Prints {
    known: HashMap<(SightRole, MediaTime), u64>,
    /// Моменты, в которых чего-то ещё нет.
    waiting: Vec<(SightRole, MediaTime)>,
    asked: Option<Instant>,
}

impl Prints {
    /// `printer` служит на один заход: он помнит открытые плёнки, а досчитать их могли с прошлого раза.
    pub(super) fn print(
        &mut self,
        (neighbours, printer): (&DustNeighbours, &mut Printer),
        role: SightRole,
        at: MediaTime,
    ) -> u64 {
        if let Some(known) = self.known.get(&(role, at)) {
            return *known;
        }
        self.ask((neighbours, printer), role, at)
    }

    fn ask(
        &mut self,
        (neighbours, printer): (&DustNeighbours, &mut Printer),
        role: SightRole,
        at: MediaTime,
    ) -> u64 {
        let mut mark = Fingerprint::default();
        let tracks = neighbours.seen_as(role);
        let is_seen = tracks
            .iter()
            .any(|track| track.clips.iter().any(|clip| clip.range.contains(at)));
        // Ноль — предмета в этот момент нет.
        let print = if is_seen {
            printer.sight(&mut mark, tracks, at);
            mark.number().max(1)
        } else {
            0
        };
        if printer.takes_wait() {
            self.waiting.push((role, at));
        }
        self.known.insert((role, at), print);
        print
    }

    /// Переспрашивает про то, чего раньше не было. Отвечает, изменилось ли что-то из уже сказанного.
    pub(super) fn ask_again(&mut self, neighbours: &DustNeighbours, printer: &mut Printer) -> bool {
        let is_early = self.asked.is_some_and(|asked| asked.elapsed() < ASK_AGAIN);
        if self.waiting.is_empty() || is_early {
            return false;
        }
        self.asked = Some(Instant::now());
        let mut is_changed = false;
        for (role, at) in std::mem::take(&mut self.waiting) {
            let before = self.known.get(&(role, at)).copied();
            is_changed |= before != Some(self.ask((neighbours, printer), role, at));
        }
        is_changed
    }
}
