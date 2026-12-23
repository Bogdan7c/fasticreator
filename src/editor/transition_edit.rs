//! Правка перехода вместе с его парой: у видео со звуком переходов на одной склейке два —
//! у картинки и у её звука, — а человек видит и правит один.

use super::EditorCommand;
use crate::model::creative::Transition;
use crate::model::ids::TransitionId;
use crate::model::project::{LinkPolicy, Project};
use crate::model::time::Time;

pub fn remove_transition(
    document: &Project,
    transition: TransitionId,
    links: LinkPolicy,
) -> EditorCommand {
    for_pair(document, transition, links, |item| {
        EditorCommand::RemoveTransition {
            transition: item.id(),
        }
    })
}

/// Каждый переход пары получает `duration`, но не длиннее, чем помещается в его клипы.
pub fn resize_transition(
    document: &Project,
    transition: TransitionId,
    duration: Time,
    links: LinkPolicy,
) -> EditorCommand {
    for_pair(document, transition, links, |item| {
        EditorCommand::SetTransitionDuration {
            transition: item.id(),
            duration: duration.min(longest_transition(document, item)),
        }
    })
}

/// Самая большая длина, до которой этот переход можно растянуть.
pub fn longest_transition(document: &Project, transition: &Transition) -> Time {
    document
        .longest_transition(transition.joint())
        .unwrap_or(transition.duration())
}

fn for_pair(
    document: &Project,
    transition: TransitionId,
    links: LinkPolicy,
    command: impl Fn(&Transition) -> EditorCommand,
) -> EditorCommand {
    let pair = document.transition_with_partner(transition, links);
    let mut commands: Vec<_> = pair.into_iter().map(command).collect();
    if commands.len() == 1 {
        return commands.remove(0);
    }
    EditorCommand::Group(commands)
}
