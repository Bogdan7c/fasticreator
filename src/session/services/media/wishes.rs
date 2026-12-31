//! Какой картинки просили для частиц последней.
//!
//! Файлы читаются разное время, и первая просьба кончается порой после второй. Картинку клип получает от последней, а поздний ответ прежней остаётся источником в библиотеке.
//! То же, если за это время картинку выбрали рукой: свежее решение человека важнее того, о чём он просил раньше.
use crate::model::{
    ids::ClipId,
    project::{Project, SequenceId},
    simulation::ParticlePicture,
};
use kernel::{Asked, Frozen};
use protocol::{ClientId, OperationId, VariantId};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
};

/// Чья это просьба. Повторить её под тем же именем — не попросить заново.
type Request = (ClientId, OperationId);

/// Кто последним просил картинку для каждого клипа каждой ветки. Копия — та же самая память.
#[derive(Clone, Default)]
pub(super) struct Wishes(Arc<Mutex<HashMap<(VariantId, ClipId), Request>>>);

/// Просьба дать клипу картинку.
#[derive(Clone)]
pub(super) struct Wish {
    wishes: Wishes,
    request: Request,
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
    pub fn wish(
        &self,
        asked: &Asked,
        frozen: &Frozen,
        (clip, sequence): (ClipId, SequenceId),
    ) -> Wish {
        let request = (asked.client, asked.operation.clone());
        let mut latest = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        latest.insert((frozen.variant, clip), request.clone());
        Wish {
            wishes: self.clone(),
            request,
            variant: frozen.variant,
            clip,
            sequence,
            before: picture_of(&frozen.document, sequence, clip),
        }
    }
}

impl Wish {
    /// Достанется ли картинка клипу: другой с тех пор не просили и не выбирали.
    pub fn is_in_force(&self, document: &Project) -> bool {
        let is_last = {
            let latest = self.wishes.0.lock().unwrap_or_else(PoisonError::into_inner);
            latest.get(&(self.variant, self.clip)) == Some(&self.request)
        };
        is_last && picture_of(document, self.sequence, self.clip) == self.before
    }
}
