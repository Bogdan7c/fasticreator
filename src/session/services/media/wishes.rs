//! Какой картинки просили для частиц последней.
//!
//! Файлы читаются разное время, и первая просьба кончается порой после второй. Картинку клип получает от последней, а поздний ответ прежней остаётся источником в библиотеке.
//! То же, если за это время картинку выбрали рукой: свежее решение человека важнее того, о чём он просил раньше.
use crate::model::{
    ids::ClipId,
    project::{Project, SequenceId},
    simulation::ParticlePicture,
};
use kernel::Frozen;
use protocol::VariantId;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
};

/// Последний номер просьбы о каждом клипе каждой ветки. Номера растут на всю программу, поэтому прежний проект с новым не спутать. Копия — та же самая память.
#[derive(Clone, Default)]
pub(super) struct Wishes(Arc<Mutex<Latest>>);

#[derive(Default)]
struct Latest {
    last: u64,
    of: HashMap<(VariantId, ClipId), u64>,
}

/// Просьба дать клипу картинку.
#[derive(Clone)]
pub(super) struct Wish {
    wishes: Wishes,
    number: u64,
    variant: VariantId,
    pub clip: ClipId,
    /// В каком монтаже он стоит.
    pub sequence: SequenceId,
    /// Какой картинка была, когда просили.
    before: Option<ParticlePicture>,
}

fn picture_of(document: &Project, sequence: SequenceId, clip: ClipId) -> Option<ParticlePicture> {
    let montage = document.montage(sequence)?;
    let mut clips = montage.clips();
    let own = clips.find(|own| own.id() == clip)?;
    own.simulation()?.picture().cloned()
}

impl Wishes {
    pub fn wish(&self, asked: &Frozen, clip: ClipId, sequence: SequenceId) -> Wish {
        let mut latest = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        latest.last += 1;
        let number = latest.last;
        latest.of.insert((asked.variant, clip), number);
        Wish {
            wishes: self.clone(),
            number,
            variant: asked.variant,
            clip,
            sequence,
            before: picture_of(&asked.document, sequence, clip),
        }
    }
}

impl Wish {
    /// Достанется ли картинка клипу: другой с тех пор не просили и не выбирали.
    pub fn is_in_force(&self, document: &Project) -> bool {
        let is_last = {
            let latest = self.wishes.0.lock().unwrap_or_else(PoisonError::into_inner);
            latest.of.get(&(self.variant, self.clip)) == Some(&self.number)
        };
        is_last && picture_of(document, self.sequence, self.clip) == self.before
    }
}
