//! Для кого заводят коннектор. Это только подсказка и начальные права: ни названием, ни профилем доверие не даётся.
use super::access::Level;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Profile {
    LocalProgram,
    CodingAgent,
    #[serde(rename = "chatgpt")]
    ChatGpt,
    ClaudeWeb,
    OwnService,
}

/// Подключалась ли такая программа на деле.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Proven {
    /// Путь проходят проверки редактора.
    Tested,
    NotTestedYet,
}

impl Proven {
    /// Пометка у имени. Проверенное не помечают.
    pub const fn note(self) -> Option<&'static str> {
        match self {
            Self::Tested => None,
            Self::NotTestedYet => Some("not tested yet"),
        }
    }
}

impl Profile {
    pub const ALL: [Self; 5] = [
        Self::LocalProgram,
        Self::CodingAgent,
        Self::ChatGpt,
        Self::ClaudeWeb,
        Self::OwnService,
    ];

    pub const fn title(self) -> &'static str {
        match self {
            Self::LocalProgram => "Program on this computer",
            Self::CodingAgent => "Coding agent",
            Self::ChatGpt => "ChatGPT",
            Self::ClaudeWeb => "Claude Web",
            Self::OwnService => "Your own service",
        }
    }

    pub const fn hint(self) -> &'static str {
        match self {
            Self::LocalProgram => "A script, a control panel or a plug-in. Uses the local channel.",
            Self::CodingAgent => {
                "An agent in your terminal. Give it the connector and the secret, not your account."
            }
            // Обе службы живут в сети, а дверь слушает только этот компьютер.
            Self::ChatGpt | Self::ClaudeWeb => {
                "Cannot reach this computer by itself: it needs a helper program that runs here."
            }
            Self::OwnService => {
                "A page or a server of yours. A page must be listed by its address."
            }
        }
    }

    pub const fn proven(self) -> Proven {
        match self {
            Self::LocalProgram => Proven::Tested,
            Self::CodingAgent | Self::ChatGpt | Self::ClaudeWeb | Self::OwnService => {
                Proven::NotTestedYet
            }
        }
    }

    /// С чего начинают. Дальше решает владелец.
    pub const fn usual_level(self) -> Level {
        match self {
            Self::LocalProgram | Self::CodingAgent => Level::Suggest,
            Self::ChatGpt | Self::ClaudeWeb | Self::OwnService => Level::Watch,
        }
    }
}
