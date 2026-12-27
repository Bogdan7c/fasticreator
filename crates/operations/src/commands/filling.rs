//! Неназванное во входе: то, что зависит от соседних полей и от монтажа, каким его застала команда.
//!
//! Меры окно снимает движком до команды и присылает готовыми. Клиенту со стороны мерить нечем, поэтому их можно не
//! называть: здесь их снимают теми же методами, что и окно.
use super::{
    ClipOperation, GraphicOperation, KeyOperation, MaskOperation, Operation, PhysicsOperation,
    RepeatOperation, TitleOperation, checks::has_axis_keys,
};
use crate::{
    fault::Fault,
    reasons,
    wire::{
        Around, Wire, amounts::FramePoint, clips::Content, copies::Copies, ids::ClipRef,
        time::Moment, tracking::Follow,
    },
};
use document::model::{
    copies::Copies as ModelCopies,
    ids::{ClipId, MaskId},
    mask::MaskVector,
    project::{Clip, Follower, LaidArea},
    ruler::{area_on_frame, drawn_area, frames_when_wrapped, one_copy_area, untouched_area},
    shape::LineEnd,
    time::Time,
};
use protocol::RefusalCode;

/// Читает поле раньше команды и подписывает отказ его именем.
macro_rules! early {
    ($around:expr, $field:ident) => {
        Wire::read($field.clone(), $around).map_err(|fault| fault.inside(stringify!($field)))?
    };
}

fn no_such(reason: &'static str) -> Fault {
    Fault::with_code(RefusalCode::NotAllowedHere, reason)
}

/// Что известно о месте, куда ляжет разбираемое: длина клипа, чьи ключи придут, и клип, от ударов которого полетят
/// частицы.
pub(super) fn surroundings<'a>(
    operation: &Operation,
    around: Around<'a>,
) -> Result<Around<'a>, Fault> {
    let on_clip = |clip: &ClipRef| {
        let id: ClipId = early!(&around, clip);
        let length = around.clip(id).map(Clip::duration);
        Ok(length.map_or(around, |length| around.with_keys_within(length)))
    };
    match operation {
        Operation::Repeat(own) => match &**own {
            RepeatOperation::AddCopies { clip, .. } => on_clip(clip),
            _ => Ok(around),
        },
        Operation::Physics(own) => match &**own {
            PhysicsOperation::Add { clip, .. } => on_clip(clip),
            PhysicsOperation::SetRelease { clip, .. } => {
                let id = early!(&around, clip);
                Ok(around.released_by(id))
            }
            _ => Ok(around),
        },
        // Прежнее движение ручки, которое ждёт под формулой, — такие же ключи этого клипа.
        Operation::Key(own) => match &**own {
            KeyOperation::Lead { clip, .. } => on_clip(clip),
            _ => Ok(around),
        },
        _ => Ok(around),
    }
}

/// Дописывает неназванное.
pub(super) fn completed(mut operation: Operation, around: &Around<'_>) -> Result<Operation, Fault> {
    match &mut operation {
        Operation::Key(own) => complete_lead(own, around)?,
        Operation::Clip(own) => complete_clip(own, around)?,
        Operation::Title(own) => {
            if let TitleOperation::PlaceCaptions { dress, .. } = &mut **own {
                // Новые субтитры перенимают вид нынешних, как и в окне.
                dress.or_suggest(|| around.project.caption_dress().map(Box::new));
                dress.0.get_or_insert_default();
            }
        }
        Operation::Repeat(own) => {
            if let RepeatOperation::AddCopies { clip, copies } = &mut **own {
                let clip = early!(around, clip);
                fit_copies(copies, clip, around);
            }
        }
        Operation::Mask(own) => complete_mask(own, around)?,
        Operation::Graphic(own) => {
            if let GraphicOperation::Fold { clips, center, .. } = &mut **own
                && center.is_none()
            {
                let clips: Vec<ClipId> = early!(around, clips);
                let middle = middle_of(&clips, None, around);
                *center = middle.as_ref().map(FramePoint::write);
            }
        }
        _ => {}
    }
    Ok(operation)
}

/// Обратное к дописыванию: чьими ударами рождаются частицы, говорит сам клип команды, второй раз его не называют.
pub(super) fn unfilled(mut operation: Operation) -> Operation {
    if let Operation::Physics(own) = &mut operation
        && let PhysicsOperation::SetRelease {
            particles: Some(particles),
            ..
        } = &mut **own
        && let Content::Particles(particles) = &mut particles.content
    {
        particles.source.clear();
    }
    operation
}

fn complete_lead(operation: &mut KeyOperation, around: &Around<'_>) -> Result<(), Fault> {
    if let KeyOperation::Lead {
        clip,
        knob,
        lead: Some(lead),
    } = operation
    {
        let owner = early!(around, clip);
        let whole = lead.clone().completed(owner, knob, around);
        **lead = whole.map_err(|fault| fault.inside("lead"))?;
    }
    Ok(())
}

fn complete_clip(operation: &mut ClipOperation, around: &Around<'_>) -> Result<(), Fault> {
    match operation {
        ClipOperation::WrapPlate {
            plate,
            titles,
            frames,
            at,
        } if frames.is_unnamed() => {
            let (plate, titles): (ClipId, Vec<ClipId>) =
                (early!(around, plate), early!(around, titles));
            let at = early!(around, at);
            let taken = frames_when_wrapped(around.project, plate, &titles, at, around.knowledge);
            let taken = taken.ok_or_else(|| no_such(reasons::CLIP_NOT_SHAPE).inside("plate"))?;
            frames.or_suggest(|| Some(taken));
        }
        ClipOperation::MakeGroup { clips, middle, at } if middle.is_unnamed() => {
            let (clips, at): (Vec<ClipId>, Time) = (early!(around, clips), early!(around, at));
            let taken = middle_of(&clips, Some(at), around);
            let taken =
                taken.ok_or_else(|| no_such(reasons::GROUP_NOTHING_VISIBLE).inside("clips"))?;
            middle.or_suggest(|| Some(taken));
        }
        ClipOperation::HoldInPlace { clip, by } => {
            let id = early!(around, clip);
            by.or_suggest(|| moved_inside(id, around));
        }
        ClipOperation::ReplaceLook { clip, look } if look.separate_axes.is_none() => {
            // Вид меняют целиком, а ключи остаются: живут ли оси порознь, решают они.
            let id: ClipId = early!(around, clip);
            let keys = around.clip(id).map(Clip::keyframes);
            look.separate_axes = keys.is_some_and(has_axis_keys).then_some(true);
        }
        _ => {}
    }
    Ok(())
}

/// Середина того, что у клипов видно, в кадре. Момент не назван — тот, когда на экране уже все.
fn middle_of(clips: &[ClipId], at: Option<Time>, around: &Around<'_>) -> Option<MaskVector> {
    let starts = clips.iter().filter_map(|id| around.project.clip(*id));
    let at = at.or_else(|| starts.map(Clip::start).max())?;
    let area = area_on_frame(around.project, clips, at, around.knowledge)?;
    Some(area.center)
}

/// На сколько предыдущая команда пакета сдвинула буквы или фигуру внутри клипа. Меряют начало клипа.
fn moved_inside(id: ClipId, around: &Around<'_>) -> Option<MaskVector> {
    let now = around.project;
    let place = now.place();
    let earlier = around.earlier.seen_from(place, around.knowledge).ok()?;
    let middle = |project: &document::model::project::Project| {
        let clip = project.clip(id)?;
        let sights = project.sights_of(id, around.knowledge);
        Some(drawn_area(clip, clip.start(), &sights)?.center)
    };
    Some(middle(now)?.minus(middle(&earlier)?))
}

/// Первые копии стоят так, как их поставило бы окно: промежутки и радиус — по размеру самого клипа.
fn fit_copies(copies: &mut Copies, id: ClipId, around: &Around<'_>) {
    let Some(clip) = around.clip(id) else {
        return;
    };
    let at = clip.start();
    let Some(area) = one_copy_area(around.project, clip, at, around.knowledge) else {
        return;
    };
    let frame = around.project.settings().frame_size();
    let style = clip.evaluated_style_at(at);
    let fitting = ModelCopies::fitting_clip(area.size, frame, &style);
    let fitting = Copies::write(&fitting).values;
    for (knob, value) in fitting.0 {
        copies.values.0.entry(knob).or_insert(value);
    }
}

fn complete_mask(operation: &mut MaskOperation, around: &Around<'_>) -> Result<(), Fault> {
    match operation {
        MaskOperation::Lay { clip, area, at, .. } => {
            let (id, at) = (early!(around, clip), early!(around, at));
            if area.is_unnamed() {
                let taken = laid_area(id, at, around);
                let taken =
                    taken.ok_or_else(|| no_such(reasons::FOLLOW_REJECTED).inside("clip"))?;
                area.or_suggest(|| Some(taken));
            }
        }
        MaskOperation::Follow {
            clip,
            mask,
            follow: Some(follow),
            seen_at,
        } => {
            let (clip, mask): (ClipId, MaskId) = (early!(around, clip), early!(around, mask));
            follow_from_here(follow, Follower::Mask { clip, mask }, seen_at, around)?;
        }
        MaskOperation::FollowObject {
            clip,
            follow: Some(follow),
            seen_at,
        } => {
            let clip = early!(around, clip);
            follow_from_here(follow, Follower::Clip(clip), seen_at, around)?;
        }
        MaskOperation::HoldEnd {
            clip,
            end,
            follow: Some(follow),
            seen_at,
        } => {
            let (clip, end): (ClipId, LineEnd) = (early!(around, clip), early!(around, end));
            follow_from_here(follow, Follower::LineEnd { clip, end }, seen_at, around)?;
        }
        _ => {}
    }
    Ok(())
}

/// Рамка клипа, каким он станет: графика в первый миг ещё не выросла и не выехала.
fn laid_area(id: ClipId, at: Time, around: &Around<'_>) -> Option<LaidArea> {
    let clip = around.clip(id)?;
    let at = match clip.compound() {
        Some(_) => Time::from_ticks(clip.start().ticks() + clip.duration().ticks() / 2),
        None => at,
    };
    untouched_area(around.project, clip, at, around.knowledge)
}

/// Отсчёт привязки: где предмет стоит в этот момент. Привязанное тогда не сдвинется.
fn follow_from_here(
    follow: &mut Follow,
    follower: Follower,
    seen_at: &Moment,
    around: &Around<'_>,
) -> Result<(), Fault> {
    if !follow.home.is_unnamed() && !follow.home_corners.is_unnamed() {
        return Ok(());
    }
    let at = early!(around, seen_at);
    let object = follow.object.clone().read(around);
    let object = object.map_err(|fault| fault.inside("object").inside("follow"))?;
    let taken = (around.project).follow_from_here(follower, object, at, around.knowledge);
    // Отсчёта нет у того, что за предметом ехать не может: то же ответил бы и документ.
    let taken = taken.ok_or_else(|| {
        let reason = match follower {
            Follower::Mask { .. } => reasons::MASK_SHAPE_WRONG,
            _ => reasons::FOLLOW_REJECTED,
        };
        no_such(reason).inside("follow")
    })?;
    follow.home.or_suggest(|| Some(taken.home));
    follow.home_corners.or_suggest(|| Some(taken.home_corners));
    Ok(())
}
