//! Какой картинки просили для частиц последней.
//!
//! Файлы читаются разное время, и первая просьба кончается порой после второй. Картинку клип получает от последней, а поздний ответ прежней остаётся источником в библиотеке.
//! То же, если за это время картинку выбрали рукой: свежее решение человека важнее того, о чём он просил раньше.
//!
//! Отсчёт — миг просьбы: какой картинка была тогда. Просьба кладёт свою поверх неё и ещё в одном случае: если уже после мига просьбы картинку дала прежняя просьба, которой эта пришла на смену.
//! Что картинка когда-то пришла из ввоза, само по себе не значит ничего: выбрать её снова мог и человек.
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
    given: Option<Given>,
}

/// Картинка, которую клипу дала одна из таких просьб.
struct Given {
    picture: ParticlePicture,
    /// Когда, по счёту самих просьб: те, чей номер меньше, просили раньше и застать её не могли.
    at: RequestNumber,
}

/// Просьба дать клипу картинку.
#[derive(Clone)]
pub(super) struct Wish {
    wishes: Wishes,
    number: RequestNumber,
    request: Request,
    variant: VariantId,
    pub clip: ClipId,
    /// В каком монтаже он стоит.
    pub sequence: SequenceId,
    /// Какой картинка была, когда просили.
    before: Option<ParticlePicture>,
}

pub(super) fn picture_of(
    document: &Project,
    sequence: SequenceId,
    clip: ClipId,
) -> Option<ParticlePicture> {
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
            number: asking.number,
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
            // Дали её после этой просьбы — значит, не человек и не раньше, чем он о нашей попросил.
            let since = known.given.as_ref().filter(|own| own.at > self.number);
            let is_from_former = since.is_some_and(|own| shown.as_ref() == Some(&own.picture));
            known.last.1 == self.request && (shown == self.before || is_from_former)
        })
    }

    /// Клип получает картинку от этой просьбы.
    pub fn gives(&self, picture: ParticlePicture) {
        let mut latest = self.wishes.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(known) = latest.get_mut(&(self.variant, self.clip)) {
            let at = RequestNumber::next();
            known.given = Some(Given { picture, at });
        }
    }
}
