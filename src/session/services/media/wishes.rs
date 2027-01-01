//! Какой картинки просили для частиц последней.
//!
//! Файлы читаются разное время, и первая просьба кончается порой после второй. Картинку клип получает от последней, а поздний ответ прежней остаётся источником в библиотеке.
//! То же, если за это время картинку выбрали рукой: свежее решение человека важнее того, о чём он просил раньше.
use crate::{
    model::{
        ids::ClipId,
        project::{Project, SequenceId},
        simulation::ParticlePicture,
    },
    session::works::craft::{Asking, RequestNumber},
};
use kernel::Frozen;
use protocol::{ClientId, OperationId, VariantId};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
};

/// Чья это просьба. Повторить её под тем же именем — не попросить заново.
type Request = (ClientId, OperationId);

/// Кто последним просил картинку для каждого клипа каждой ветки. Последний — кого позже приняли, а не чью просьбу позже составили. Копия — та же самая память.
#[derive(Clone, Default)]
pub(super) struct Wishes(Arc<Mutex<HashMap<(VariantId, ClipId), Known>>>);

struct Known {
    last: (RequestNumber, Request),
    /// Картинка, которую клипу дала одна из таких просьб. Застал её следующий — это не выбор человека, и ждать ей уступать нечего.
    given: Option<ParticlePicture>,
}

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
        asking: &Asking<'_>,
        frozen: &Frozen,
        (clip, sequence): (ClipId, SequenceId),
    ) -> Wish {
        let request = (asking.asked.client, asking.asked.operation.clone());
        let mut latest = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let own = (asking.number, request.clone());
        let known = latest.entry((frozen.variant, clip));
        let known = known.or_insert_with(|| Known {
            last: own.clone(),
            given: None,
        });
        if known.last.0 < own.0 {
            known.last = own;
        }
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
        let shown = picture_of(document, self.sequence, self.clip);
        let latest = self.wishes.0.lock().unwrap_or_else(PoisonError::into_inner);
        let known = latest.get(&(self.variant, self.clip));
        known.is_some_and(|known| {
            let is_untouched = shown == self.before || (shown.is_some() && shown == known.given);
            known.last.1 == self.request && is_untouched
        })
    }

    /// Клип получает картинку от этой просьбы.
    pub fn gives(&self, picture: ParticlePicture) {
        let mut latest = self.wishes.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(known) = latest.get_mut(&(self.variant, self.clip)) {
            known.given = Some(picture);
        }
    }
}
