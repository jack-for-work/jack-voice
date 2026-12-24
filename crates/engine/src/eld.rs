use crate::Locale;
use std::ffi::{CStr, CString, c_char, c_float, c_int};
use std::sync::Once;

#[repr(C)]
struct Score {
    language: *const c_char,
    score: c_float,
}

#[repr(C)]
struct Detection {
    language: *const c_char,
    reliable: c_int,
    n_scores: c_int,
    scores: [Score; 20],
}

unsafe extern "C" {
    fn eldc_init();
    fn eldc_set_languages(codes: *const c_char) -> *const c_char;
    fn eldc_detect_details(text: *const c_char, result: *mut Detection);
}

static START: Once = Once::new();

/// The most likely reply language of `text` and whether ELD is sure of it.
pub fn detect(text: &str) -> Option<(Locale, bool)> {
    START.call_once(|| {
        // SAFETY: ELD needs its one-time setup to finish before any detection, and `Once` ensures it.
        unsafe {
            eldc_init();
            eldc_set_languages(c"en,no,pt".as_ptr());
        }
    });
    let text = CString::new(text.replace('\0', " ")).ok()?;
    let mut detection = std::mem::MaybeUninit::<Detection>::zeroed();
    // SAFETY: `text` is NUL-terminated, and zeroed integers, floats and null pointers are valid.
    let detection = unsafe {
        eldc_detect_details(text.as_ptr(), detection.as_mut_ptr());
        detection.assume_init()
    };
    if detection.language.is_null() {
        return None;
    }
    // SAFETY: ELD returns language codes in static storage.
    let locale = match unsafe { CStr::from_ptr(detection.language) }.to_bytes() {
        b"en" => Locale::En,
        b"no" => Locale::Nb,
        b"pt" => Locale::Pt,
        _ => return None,
    };
    Some((locale, detection.reliable != 0))
}

#[cfg(test)]
mod tests {
    use super::detect;
    use crate::Locale;

    #[test]
    fn short_spoken_phrases_get_their_own_language() {
        for (text, locale) in [
            ("Claro, vamos falar em português.", Locale::Pt),
            ("As datas estão corretas.", Locale::Pt),
            ("Selvfølgelig, vi kan snakke norsk.", Locale::Nb),
            ("Det ordner jeg.", Locale::Nb),
            ("Datoene stemmer.", Locale::Nb),
            ("Sure, let's speak English.", Locale::En),
            ("The dates are correct.", Locale::En),
        ] {
            assert_eq!(detect(text), Some((locale, true)), "{text}");
        }
        assert_eq!(detect("Pode deixar."), Some((Locale::Pt, false)));
    }

    #[test]
    fn text_without_words_has_no_language() {
        for text in ["", "123", "\0", "👍"] {
            assert_eq!(detect(text), None, "{text:?}");
        }
    }
}
