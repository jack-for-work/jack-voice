mod audio;
mod eld;
mod engine;
mod espeak;
mod frontend;
mod nb_uttale;
mod normalize;
mod panic;
mod protocol;
mod webrtc;

pub use engine::Engine;
pub use panic::install_panic_hook;
pub use protocol::{Cancellation, Synthesizer, serve};

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
pub enum Locale {
    #[serde(rename = "en")]
    En,
    #[serde(rename = "nb-NO")]
    Nb,
    #[serde(rename = "pt-BR")]
    Pt,
}

impl Locale {
    fn voice(self) -> &'static std::ffi::CStr {
        match self {
            Self::En => c"en-us",
            Self::Nb => c"nb",
            Self::Pt => c"pt-br",
        }
    }

    fn multiplier(self, speed: Speed) -> f32 {
        let steps = match self {
            Self::En => [1.0, 1.3, 1.35],
            Self::Nb => [1.3, 1.4, 1.43],
            Self::Pt => [1.15, 1.35, 1.42],
        };
        steps[speed as usize]
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Speed {
    Slow,
    Normal,
    Fast,
}

#[cfg(test)]
mod tests {
    use super::{Locale, Speed};

    #[test]
    fn fast_speed_multipliers_match_locale_presets() {
        assert_eq!(Locale::En.multiplier(Speed::Fast), 1.35);
        assert_eq!(Locale::Nb.multiplier(Speed::Fast), 1.43);
        assert_eq!(Locale::Pt.multiplier(Speed::Fast), 1.42);
    }
}
