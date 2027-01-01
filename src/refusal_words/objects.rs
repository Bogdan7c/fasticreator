//! Отказы служб о предметах на картинке словами.
use kernel::reasons;

/// Слова к причине, если она отсюда.
pub(super) fn words_for(reason: &str) -> Option<&'static str> {
    Some(match reason {
        reasons::TRACKING_MODEL_ABSENT => {
            "The tracking model is gone from this computer. Download it again or switch it off in the tracking settings."
        }
        reasons::MEDIA_FILE_CHANGED => {
            "The video file was replaced while it was being watched. Try again."
        }
        reasons::TRACKING_REPAIRING => {
            "This object is already being fixed. Wait for that to finish or stop it first."
        }
        reasons::TRACKING_FRAME_GONE => {
            "The new video ends before the frame where this object was outlined. Track the object again with a new box."
        }
        reasons::TRACKING_PATH_CHANGED => {
            "The path has changed meanwhile, so it was left alone. Press Track again to look for it anew."
        }
        reasons::TRACKING_NOT_SEARCHING => "This search is already over.",
        reasons::TRACKING_NOTHING_TO_COVER => {
            "Nothing can pass in front of this clip now: it does not lie on a surface or is not shown."
        }
        reasons::MASKS_NOT_SHOWN => {
            "This mask is not used now, so there is nothing to cut out. Turn the clip and its track on first."
        }
        reasons::CLIP_NOT_STEADIED => {
            "Stabilization is off for this clip, so there is nothing to study. Turn it on first."
        }
        reasons::TRACKING_NOTHING_HERE => {
            "There is nothing to follow at this point of the picture."
        }
        reasons::TRACKING_CLIP_CUT => {
            "The clip was cut while its target was being tracked, so nothing follows it now. Select a part and use Track an object."
        }
        reasons::MASKS_NOTHING_HERE => "There is nothing to cut out at this place of the picture.",
        reasons::MASKS_OTHER_FRAME => {
            "The object was picked on another frame. Show the change there."
        }
        reasons::MASKS_FIXED_BY_HAND => {
            "This frame is fixed by hand, so points do not change it. Use the brush."
        }
        reasons::TRACKING_SURFACES_ABSENT => {
            "The network that sees flat surfaces is gone from this computer. Download it again."
        }
        reasons::COLOR_NO_SHOT => "There is no clip with a picture under the playhead.",
        reasons::COLOR_NOTHING_TO_MATCH => "One of the frames is empty, there is nothing to match.",
        reasons::MASKS_MODEL_ABSENT => {
            "The network that cuts out objects is gone from this computer. Download it again."
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::refusal_words::{core_refusal_text, work_refusal_text};
    use protocol::{Refusal, RefusalCode};

    #[test]
    fn every_reason_of_an_object_service_has_its_own_words() {
        let common = core_refusal_text(&Refusal::new(RefusalCode::Failed));
        for reason in [
            reasons::TRACKING_MODEL_ABSENT,
            reasons::MEDIA_FILE_CHANGED,
            reasons::TRACKING_REPAIRING,
            reasons::TRACKING_FRAME_GONE,
            reasons::TRACKING_PATH_CHANGED,
            reasons::TRACKING_NOT_SEARCHING,
            reasons::TRACKING_NOTHING_TO_COVER,
            reasons::MASKS_NOT_SHOWN,
            reasons::CLIP_NOT_STEADIED,
            reasons::TRACKING_NOTHING_HERE,
            reasons::TRACKING_CLIP_CUT,
            reasons::MASKS_NOTHING_HERE,
            reasons::MASKS_OTHER_FRAME,
            reasons::MASKS_FIXED_BY_HAND,
            reasons::TRACKING_SURFACES_ABSENT,
            reasons::COLOR_NO_SHOT,
            reasons::COLOR_NOTHING_TO_MATCH,
            reasons::MASKS_MODEL_ABSENT,
        ] {
            let refusal = Refusal::new(RefusalCode::Failed).because(reason);
            let text = work_refusal_text(&refusal, None);
            assert!(!text.contains(common), "{reason}: {text}");
        }
    }
}
