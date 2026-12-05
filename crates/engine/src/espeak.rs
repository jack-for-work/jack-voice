use crate::Locale;
use anyhow::{Context, Result, ensure};
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::ptr;
use std::sync::{Mutex, MutexGuard};
use tempfile::TempDir;

const AUDIO_OUTPUT_SYNCHRONOUS: c_int = 2;
const INITIALIZE_DONT_EXIT: c_int = 0x8000;
const CHARS_UTF8: c_int = 1;
const IPA_WITH_CARET_TIES: c_int = 0x02 | 0x80 | ((b'^' as c_int) << 8);

unsafe extern "C" {
    fn espeak_Initialize(
        output: c_int,
        buflen: c_int,
        path: *const c_char,
        options: c_int,
    ) -> c_int;
    fn espeak_SetVoiceByName(name: *const c_char) -> c_int;
    fn espeak_TextToPhonemes(
        text: *mut *const c_void,
        text_mode: c_int,
        phoneme_mode: c_int,
    ) -> *const c_char;
    fn espeak_Terminate() -> c_int;
}

macro_rules! asset {
    ($file:literal) => {
        (
            $file,
            include_bytes!(concat!(
                env!("OUT_DIR"),
                "/espeak-build/espeak-ng-data/",
                $file
            )),
        )
    };
}

const DATA: &[(&str, &[u8])] = &[
    asset!("intonations"),
    asset!("phondata"),
    asset!("phonindex"),
    asset!("phontab"),
    asset!("en_dict"),
    asset!("no_dict"),
    asset!("pt_dict"),
    asset!("lang/gmw/en"),
    asset!("lang/gmw/en-US"),
    asset!("lang/gmq/nb"),
    asset!("lang/roa/pt-BR"),
];

struct State {
    _data: TempDir,
    users: usize,
}

static LIBRARY: Mutex<Option<State>> = Mutex::new(None);

fn lock() -> MutexGuard<'static, Option<State>> {
    // Calls into eSpeak and access to its process-global state must never overlap.
    LIBRARY.lock().unwrap_or_else(|error| error.into_inner())
}

pub struct Espeak(());

impl Espeak {
    pub fn new() -> Result<Self> {
        let mut library = lock();
        if let Some(state) = library.as_mut() {
            state.users += 1;
        } else {
            let data = tempfile::Builder::new()
                .prefix("jack-voice-")
                .tempdir()
                .context("create private directory for embedded eSpeak NG data")?;
            for (name, bytes) in DATA {
                let path = data.path().join("espeak-ng-data").join(name);
                fs::create_dir_all(
                    path.parent()
                        .expect("embedded asset has a parent directory"),
                )?;
                fs::write(path, bytes)?;
            }
            let path = CString::new(data.path().as_os_str().as_bytes())?;
            // eSpeak copies the path during initialization. The directory lives until termination.
            let rate = unsafe {
                espeak_Initialize(
                    AUDIO_OUTPUT_SYNCHRONOUS,
                    0,
                    path.as_ptr(),
                    INITIALIZE_DONT_EXIT,
                )
            };
            ensure!(rate > 0, "eSpeak NG initialization failed ({rate})");
            *library = Some(State {
                _data: data,
                users: 1,
            });
        }
        Ok(Self(()))
    }

    pub fn phonemes(&self, words: &str, locale: Locale) -> Result<String> {
        let words = CString::new(words).context("NUL in speech text")?;
        let _library = lock();
        // The mutex serializes all calls. Both input C strings outlive the native calls.
        let status = unsafe { espeak_SetVoiceByName(locale.voice().as_ptr()) };
        ensure!(
            status == 0,
            "eSpeak NG voice {locale:?} unavailable ({status})"
        );
        let mut remaining = words.as_ptr().cast::<c_void>();
        let mut result = String::new();
        while !remaining.is_null() {
            let previous = remaining;
            let phones =
                unsafe { espeak_TextToPhonemes(&mut remaining, CHARS_UTF8, IPA_WITH_CARET_TIES) };
            if !phones.is_null() {
                // The library owns the string until the next native call.
                let clause = unsafe { CStr::from_ptr(phones) }.to_str()?.trim();
                if !clause.is_empty() {
                    if !result.is_empty() {
                        result.push(' ');
                    }
                    result.push_str(clause);
                }
            }
            if ptr::eq(previous, remaining) {
                break;
            }
        }
        Ok(result)
    }
}

impl Drop for Espeak {
    fn drop(&mut self) {
        let mut library = lock();
        let state = library.as_mut().expect("a live handle owns eSpeak NG");
        state.users -= 1;
        if state.users == 0 {
            // No handles or native calls remain while the mutex is held.
            unsafe { espeak_Terminate() };
            *library = None;
        }
    }
}
