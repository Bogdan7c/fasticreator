//! Какие маски и накидки есть в документе и какие из них показывает монтаж.
//!
//! Решает это собранный монтаж ([`masks_shown`]), и другого списка у служб нет. Собирают его, только если в документе есть хоть один вырезанный предмет или поверхность, перед
//! которой проходят, и один раз на версию документа.
use super::{super::footage::print_of, known_films::Print};
use crate::{
    engine::{
        cutouts::CutoutRecipe,
        mask_making::{ShownMasks, masks_shown, shelves_for},
    },
    model::{
        ids::{ClipId, MaskId, MediaId},
        knowledge::Knowledge,
        project::{Place, Project, SequenceId},
    },
};
use media_engine::timeline::{ShownTakes, Takes, Veil};
use protocol::VariantId;
use std::{
    collections::HashSet,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

/// Маска-предмет на клипе.
pub(super) struct MaskHere {
    pub clip: ClipId,
    pub mask: MaskId,
    /// Её плёнка. `None` — сейчас маску никто не показывает.
    pub cut: Option<Arc<Cut>>,
}

/// Плёнка одного предмета: он сам и всё, что из его файла показывают. У половинок разрезанного клипа она общая.
pub(super) struct Cut {
    pub shown: ShownTakes,
    pub source: MediaId,
    pub print: Print,
}

/// Клип, который просит накидку.
pub(super) struct CoverHere {
    pub clip: ClipId,
    /// `None` — сейчас клип никто не показывает.
    pub covering: Option<Arc<Covering>>,
}

/// Накидка: у всех клипов на одной поверхности она общая.
pub(super) struct Covering {
    pub veil: Arc<Veil>,
    pub source: MediaId,
    pub print: Print,
}

/// То и другое — в порядке монтажа.
#[derive(Default)]
pub(super) struct Survey {
    pub masks: Vec<MaskHere>,
    pub covers: Vec<CoverHere>,
}

impl Survey {
    /// `recipe` — с именами сетей вместо папок.
    fn of(document: &Project, recipe: &CutoutRecipe) -> Self {
        let present = Present::in_document(document, recipe);
        if present.masks.is_empty() && present.covers.is_empty() {
            return Self::default();
        }
        let shown = present.shown_in(document, recipe);
        // Счётчик самого файла: сменили файл на том же месте — плёнка уже другая.
        let version_of = |source| {
            let source = document.media_source(source);
            source.map(|source| source.content_key().revision().value())
        };
        let mut cuts: Vec<Arc<Cut>> = Vec::new();
        for own in shown.cutouts {
            let known = present.masks.iter().find(|mask| mask.takes == own.takes);
            let Some(source) = known.map(|mask| mask.source) else {
                debug_assert!(false, "монтаж показывает маску, которой нет в документе");
                continue;
            };
            let rate = own.frame_rate;
            let spans: Vec<_> = own
                .spans
                .iter()
                .map(|span| (span.start, span.end))
                .collect();
            let rate = (rate.numerator, rate.denominator);
            let print = print_of(&(own.takes.print(), spans, rate, version_of(source)));
            cuts.push(Arc::new(Cut {
                shown: own,
                source,
                print,
            }));
        }
        let cut_of = |takes: &Takes| cuts.iter().find(|cut| cut.shown.takes == *takes).cloned();
        let mut coverings: Vec<Arc<Covering>> = Vec::new();
        let mut covering_of = |clip: ClipId, source| {
            let need = shown.veils.iter().find(|need| need.clip == clip.value())?;
            let known = coverings.iter().find(|own| own.veil == need.veil);
            if let Some(known) = known {
                return Some(Arc::clone(known));
            }
            let own = Arc::new(Covering {
                print: print_of(&(need.veil.print(), version_of(source))),
                veil: Arc::clone(&need.veil),
                source,
            });
            coverings.push(Arc::clone(&own));
            Some(own)
        };
        Self {
            masks: present
                .masks
                .iter()
                .map(|own| MaskHere {
                    clip: own.clip,
                    mask: own.mask,
                    cut: cut_of(&own.takes),
                })
                .collect(),
            covers: present
                .covers
                .iter()
                .map(|own| CoverHere {
                    clip: own.clip,
                    covering: covering_of(own.clip, own.source),
                })
                .collect(),
        }
    }

    pub fn mask(&self, clip: ClipId, mask: MaskId) -> Option<&MaskHere> {
        let mut masks = self.masks.iter();
        masks.find(|own| (own.clip, own.mask) == (clip, mask))
    }

    pub fn cover(&self, clip: ClipId) -> Option<&CoverHere> {
        self.covers.iter().find(|own| own.clip == clip)
    }
}

/// Всё вырезанное и накрытое в документе, показывают его или нет.
struct Present {
    masks: Vec<MaskPresent>,
    covers: Vec<CoverPresent>,
}

struct MaskPresent {
    sequence: SequenceId,
    clip: ClipId,
    mask: MaskId,
    source: MediaId,
    takes: Takes,
}

struct CoverPresent {
    sequence: SequenceId,
    clip: ClipId,
    source: MediaId,
}

impl Present {
    fn in_document(document: &Project, recipe: &CutoutRecipe) -> Self {
        let shelves = shelves_for(recipe);
        let (mut masks, mut covers) = (Vec::new(), Vec::new());
        for (sequence, montage) in document.sequences() {
            for clip in montage.clips() {
                let source = clip.media_source().and_then(|id| document.media_source(id));
                let objects = clip.all_masks().filter_map(|(_, mask)| {
                    let (source, object) = (source?, mask.object()?);
                    Some(MaskPresent {
                        sequence,
                        clip: clip.id(),
                        mask: mask.id(),
                        source: source.id(),
                        takes: shelves.takes(source, object)?,
                    })
                });
                masks.extend(objects);
                let follow = clip.follow().filter(|follow| follow.watches_surface());
                let object = follow.and_then(|own| document.tracked_objects().get(own.object));
                covers.extend(object.map(|object| CoverPresent {
                    sequence,
                    clip: clip.id(),
                    source: object.source(),
                }));
            }
        }
        Self { masks, covers }
    }

    /// Что из этого показывают. Монтаж, вложенный в главный, виден уже из него; а который не вложен никуда, человек правит, открыв его отдельно, и собирают его тоже отдельно.
    fn shown_in(&self, document: &Project, recipe: &CutoutRecipe) -> ShownMasks {
        let mut shown = ShownMasks::default();
        // Какой кусок файла показывает клип и где лежит поверхность, от ответов других служб не зависит: ни от выправленной камеры, ни от услышанного.
        let (knowledge, offline) = (Knowledge::default(), HashSet::new());
        for (sequence, _) in document.sequences() {
            if self.is_seen(sequence, &shown) {
                continue;
            }
            let seen = document.seen_from(Place::of(sequence), &knowledge);
            let seen = seen.unwrap_or_else(|_| document.clone());
            match masks_shown(&seen, &knowledge, &offline, recipe) {
                Ok(own) => shown.join(own),
                // Такой монтаж не показать и в окне: там об этом и скажут.
                Err(why) => eprintln!("Какие маски нужны монтажу, не узнать: {why}"),
            }
        }
        shown
    }

    /// Нет ли в этом монтаже такого, чего ещё не видели.
    fn is_seen(&self, sequence: SequenceId, shown: &ShownMasks) -> bool {
        let mut masks = self.masks.iter().filter(|own| own.sequence == sequence);
        let mut covers = self.covers.iter().filter(|own| own.sequence == sequence);
        let has_takes = |own: &MaskPresent| shown.cutouts.iter().any(|cut| cut.takes == own.takes);
        let has_veil = |own: &CoverPresent| {
            let mut veils = shown.veils.iter();
            veils.any(|need| need.clip == own.clip.value())
        };
        masks.all(has_takes) && covers.all(has_veil)
    }
}

/// Какие монтажи уже смотрели, по одному на ветку. Обе службы спрашивают об одном и том же, и второй раз его не собирают.
#[derive(Default)]
pub(super) struct Surveys(Mutex<Vec<Looked>>);

struct Looked {
    variant: VariantId,
    document: Project,
    recipe: CutoutRecipe,
    survey: Arc<Survey>,
}

impl Surveys {
    fn looked(&self) -> MutexGuard<'_, Vec<Looked>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn of(&self, variant: VariantId, document: &Project, recipe: &CutoutRecipe) -> Arc<Survey> {
        let known = {
            let looked = self.looked();
            let known = looked.iter().find(|own| {
                own.variant == variant && own.recipe == *recipe && own.document.is_same(document)
            });
            known.map(|own| Arc::clone(&own.survey))
        };
        // Собирают вне замка: пока одна служба считает, другая не ждёт.
        known.unwrap_or_else(|| {
            let survey = Arc::new(Survey::of(document, recipe));
            let mut looked = self.looked();
            looked.retain(|own| own.variant != variant);
            looked.push(Looked {
                variant,
                document: document.clone(),
                recipe: recipe.clone(),
                survey: Arc::clone(&survey),
            });
            survey
        })
    }

    /// Остальных веток больше нет.
    pub fn keep(&self, open: &[VariantId]) {
        self.looked().retain(|own| open.contains(&own.variant));
    }
}
