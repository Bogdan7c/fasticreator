//! По чему узнают звук инструмента, который уже слушали.
//!
//! У файла есть имя и содержимое, а звук клипа с инструментом складывается из нот и ручек. Приметой служит всё, что в нём
//! слышно, и ничего сверх того: клип сдвинули или переименовали — слушать его заново незачем.
use super::{Clip, Project};
use crate::model::{
    ids::ClipId,
    performance::{Performance, Plays},
    project::SequenceId,
    sound_nodes::{Wakes, wakes},
    time::{TICKS_PER_SECOND, Time},
};
use std::{
    fmt::{self, Debug, Write},
    hash::{DefaultHasher, Hasher},
};

/// Примета звука. Живёт, пока программа запущена: в файл она не идёт.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PlayedKey(u64);

impl PlayedKey {
    /// Число, по которому один звук отличают от другого. Живёт оно столько же, сколько сама примета.
    pub const fn value(self) -> u64 {
        self.0
    }
}

/// Так часто спрашивают ручку, которая едет: чаще её хода не слышит и движение под звук.
const LOOK: Time = Time::from_ticks(TICKS_PER_SECOND / 50);

/// Пишет описания прямо в примету, не собирая из них строку.
struct Printer(DefaultHasher);

impl Write for Printer {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.0.write(text.as_bytes());
        Ok(())
    }
}

impl Printer {
    fn note(&mut self, seen: &impl Debug) {
        // Печатать в примету неудачно не бывает: места ей не нужно.
        let _ = write!(self, "{seen:?};");
    }
}

impl Project {
    /// Примета звука клипа. `None` — играть за него некому, играть нечего или он отвечает на удары: что в них слышно,
    /// знает только физика.
    pub fn played_key(&self, clip: &Clip) -> Option<PlayedKey> {
        let performance = clip.performance()?;
        let instrument = performance.found()?;
        let node = instrument.node()?;
        let mut print = Printer(DefaultHasher::new());
        print.note(&(&instrument.kind, clip.duration()));
        if wakes(node) == Wakes::Itself {
            // Порывы ветра привязаны к месту на монтаже.
            print.note(&clip.start());
        } else {
            let Plays::Pattern { .. } = performance.plays() else {
                return None;
            };
            self.print_notes(clip, performance, &mut print)?;
        }
        let looks = clip.duration().ticks() / LOOK.ticks();
        for knob in instrument.knobs() {
            let id = knob.id();
            let keyframes = performance.keyframes();
            let moves = keyframes.track(id).is_some() || keyframes.lead(id).is_some();
            let looks = if moves { looks } else { 0 };
            for look in 0..=looks {
                let at = Time::from_ticks(look * LOOK.ticks());
                print.note(&performance.value_at(id, at));
            }
        }
        Some(PlayedKey(print.0.finish()))
    }

    /// `None` — в окне клипа ни одной ноты.
    fn print_notes(&self, clip: &Clip, own: &Performance, print: &mut Printer) -> Option<()> {
        let placing = self.placing(clip)?;
        let played = placing.played();
        let part = placing.pattern().part(own.instrument())?;
        for own in &played {
            let within = [own.timeline.start(), own.timeline.end()];
            let within = within.map(|at| at.ticks() - clip.start().ticks());
            let note = part.get(own.note)?;
            print.note(&(
                within,
                own.is_held_over,
                note.pitch,
                note.strength,
                &note.expression,
            ));
        }
        (!played.is_empty()).then_some(())
    }

    /// Клип, который так звучит. `None` — с тех пор ноты поправили.
    pub fn player_of(&self, key: PlayedKey) -> Option<(SequenceId, ClipId)> {
        self.sequences().find_map(|(sequence, montage)| {
            let mut clips = montage.clips().filter(|clip| clip.performance().is_some());
            let clip = clips.find(|clip| self.played_key(clip) == Some(key))?;
            Some((sequence, clip.id()))
        })
    }
}
