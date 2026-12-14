//! Spell checking through Windows' built-in COM Spell Checking API (`ISpellChecker`).
//! No dictionary is bundled; "Add to dictionary" writes straight to the user's Windows dictionary.
use std::ffi::c_void;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{RPC_E_CHANGED_MODE, S_FALSE, S_OK};
use windows_sys::Win32::Globalization::{
    CORRECTIVE_ACTION, CORRECTIVE_ACTION_DELETE, CORRECTIVE_ACTION_GET_SUGGESTIONS, CORRECTIVE_ACTION_REPLACE, GetUserDefaultLocaleName,
    SpellCheckerFactory,
};
use windows_sys::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize};
use windows_sys::core::{BOOL, GUID, HRESULT, PCWSTR, PWSTR};

use crate::markup;

const IID_ISPELL_CHECKER_FACTORY: GUID = GUID::from_u128(0x8e018a9d_2415_4677_bf08_794ea61f94bb);

#[repr(C)]
struct IUnknownVtbl {
    query_interface: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
}

#[repr(C)]
struct IEnumString {
    vtbl: *const IEnumStringVtbl,
}

#[repr(C)]
struct IEnumStringVtbl {
    base: IUnknownVtbl,
    next: unsafe extern "system" fn(*mut IEnumString, u32, *mut PWSTR, *mut u32) -> HRESULT,
}

#[repr(C)]
struct ISpellingError {
    vtbl: *const ISpellingErrorVtbl,
}

#[repr(C)]
struct ISpellingErrorVtbl {
    base: IUnknownVtbl,
    get_start_index: unsafe extern "system" fn(*mut ISpellingError, *mut u32) -> HRESULT,
    get_length: unsafe extern "system" fn(*mut ISpellingError, *mut u32) -> HRESULT,
    get_corrective_action: unsafe extern "system" fn(*mut ISpellingError, *mut CORRECTIVE_ACTION) -> HRESULT,
    get_replacement: unsafe extern "system" fn(*mut ISpellingError, *mut PWSTR) -> HRESULT,
}

#[repr(C)]
struct IEnumSpellingError {
    vtbl: *const IEnumSpellingErrorVtbl,
}

#[repr(C)]
struct IEnumSpellingErrorVtbl {
    base: IUnknownVtbl,
    next: unsafe extern "system" fn(*mut IEnumSpellingError, *mut *mut ISpellingError) -> HRESULT,
}

#[repr(C)]
struct ISpellChecker {
    vtbl: *const ISpellCheckerVtbl,
}

#[repr(C)]
struct ISpellCheckerVtbl {
    base: IUnknownVtbl,
    get_language_tag: unsafe extern "system" fn(*mut ISpellChecker, *mut PWSTR) -> HRESULT,
    check: unsafe extern "system" fn(*mut ISpellChecker, PCWSTR, *mut *mut IEnumSpellingError) -> HRESULT,
    suggest: unsafe extern "system" fn(*mut ISpellChecker, PCWSTR, *mut *mut IEnumString) -> HRESULT,
    add: unsafe extern "system" fn(*mut ISpellChecker, PCWSTR) -> HRESULT,
    ignore: unsafe extern "system" fn(*mut ISpellChecker, PCWSTR) -> HRESULT,
}

#[repr(C)]
struct ISpellCheckerFactory {
    vtbl: *const ISpellCheckerFactoryVtbl,
}

#[repr(C)]
struct ISpellCheckerFactoryVtbl {
    base: IUnknownVtbl,
    get_supported_languages: unsafe extern "system" fn(*mut ISpellCheckerFactory, *mut *mut IEnumString) -> HRESULT,
    is_supported: unsafe extern "system" fn(*mut ISpellCheckerFactory, PCWSTR, *mut BOOL) -> HRESULT,
    create_spell_checker: unsafe extern "system" fn(*mut ISpellCheckerFactory, PCWSTR, *mut *mut ISpellChecker) -> HRESULT,
}

unsafe fn release_com(ptr: *mut c_void) {
    if !ptr.is_null() {
        let vtbl = unsafe { *(ptr as *const *const IUnknownVtbl) };
        unsafe { ((*vtbl).release)(ptr) };
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Reads a COM-allocated wide string and frees it with `CoTaskMemFree`.
unsafe fn take_co_string(ptr: PWSTR) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    let mut len = 0usize;
    while unsafe { *ptr.add(len) } != 0 {
        len += 1;
    }
    let s = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(ptr, len) });
    unsafe { CoTaskMemFree(ptr.cast()) };
    Some(s)
}

unsafe fn drain_enum_strings(en: *mut IEnumString, limit: usize) -> Vec<String> {
    let mut out = Vec::new();
    while out.len() < limit {
        let mut item: PWSTR = null_mut();
        let mut fetched = 0u32;
        let hr = unsafe { ((*(*en).vtbl).next)(en, 1, &mut item, &mut fetched) };
        if hr != S_OK || fetched == 0 {
            break;
        }
        if let Some(s) = unsafe { take_co_string(item) }
            && !s.is_empty()
        {
            out.push(s);
        }
    }
    out
}

fn user_locale() -> Option<String> {
    let mut buf = [0u16; 85];
    let n = unsafe { GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32) };
    (n > 1).then(|| String::from_utf16_lossy(&buf[..(n as usize - 1)]))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Suggest,
    Replace,
    Delete,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mistake {
    /// Char range in the note's text.
    pub start: usize,
    pub end: usize,
    pub action: Action,
    /// Suggested replacement Windows supplies directly for `Action::Replace`.
    pub replacement: Option<String>,
}

pub struct Checker {
    inner: *mut ISpellChecker,
    com_owned: bool,
}

impl Drop for Checker {
    fn drop(&mut self) {
        unsafe { release_com(self.inner.cast()) };
        if self.com_owned {
            unsafe { CoUninitialize() };
        }
    }
}

impl Checker {
    /// Creates a spell checker for the user's Windows locale, falling back to `en-US` or the first
    /// installed language. Returns `None` if Windows has no spell checker available.
    pub fn new() -> Option<Checker> {
        let hr = unsafe { CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) };
        let com_owned = if hr == S_OK || hr == S_FALSE {
            true
        } else if hr == RPC_E_CHANGED_MODE {
            false
        } else {
            return None;
        };

        let mut factory_raw: *mut c_void = null_mut();
        let hr = unsafe { CoCreateInstance(&SpellCheckerFactory, null_mut(), CLSCTX_INPROC_SERVER, &IID_ISPELL_CHECKER_FACTORY, &mut factory_raw) };
        if hr < 0 || factory_raw.is_null() {
            if com_owned {
                unsafe { CoUninitialize() };
            }
            return None;
        }
        let factory = factory_raw as *mut ISpellCheckerFactory;

        let mut candidates = Vec::new();
        if let Some(loc) = user_locale() {
            candidates.push(loc);
        }
        if !candidates.iter().any(|l| l.eq_ignore_ascii_case("en-US")) {
            candidates.push("en-US".to_owned());
        }

        let supported = |lang: &str| -> bool {
            let w = wide(lang);
            let mut ok: BOOL = 0;
            unsafe { ((*(*factory).vtbl).is_supported)(factory, w.as_ptr(), &mut ok) == S_OK && ok != 0 }
        };

        let lang = candidates.into_iter().find(|l| supported(l)).or_else(|| {
            let mut en: *mut IEnumString = null_mut();
            let hr = unsafe { ((*(*factory).vtbl).get_supported_languages)(factory, &mut en) };
            if hr < 0 || en.is_null() {
                return None;
            }
            let langs = unsafe { drain_enum_strings(en, 1) };
            unsafe { release_com(en.cast()) };
            langs.into_iter().next()
        });

        let checker = lang.and_then(|tag| {
            let w = wide(&tag);
            let mut ptr: *mut ISpellChecker = null_mut();
            let hr = unsafe { ((*(*factory).vtbl).create_spell_checker)(factory, w.as_ptr(), &mut ptr) };
            (hr >= 0 && !ptr.is_null()).then_some(ptr)
        });
        unsafe { release_com(factory.cast()) };

        match checker {
            Some(inner) => Some(Checker { inner, com_owned }),
            None => {
                if com_owned {
                    unsafe { CoUninitialize() };
                }
                None
            }
        }
    }

    /// Checks a note's text, skipping checklist/bullet prefixes, inline markup markers and URLs.
    pub fn check(&self, text: &str) -> Vec<Mistake> {
        if text.is_empty() {
            return Vec::new();
        }
        let (utf16, to_char) = sanitize_for_check(text);
        let mut en: *mut IEnumSpellingError = null_mut();
        let hr = unsafe { ((*(*self.inner).vtbl).check)(self.inner, utf16.as_ptr(), &mut en) };
        if hr < 0 || en.is_null() {
            return Vec::new();
        }
        let mut out = Vec::new();
        loop {
            let mut err: *mut ISpellingError = null_mut();
            let hr = unsafe { ((*(*en).vtbl).next)(en, &mut err) };
            if hr != S_OK || err.is_null() {
                break;
            }
            let mut start_u16 = 0u32;
            let mut len_u16 = 0u32;
            let mut action_raw: CORRECTIVE_ACTION = 0;
            let ok = unsafe {
                ((*(*err).vtbl).get_start_index)(err, &mut start_u16) == S_OK
                    && ((*(*err).vtbl).get_length)(err, &mut len_u16) == S_OK
                    && ((*(*err).vtbl).get_corrective_action)(err, &mut action_raw) == S_OK
            };
            let action = match action_raw {
                CORRECTIVE_ACTION_GET_SUGGESTIONS => Some(Action::Suggest),
                CORRECTIVE_ACTION_REPLACE => Some(Action::Replace),
                CORRECTIVE_ACTION_DELETE => Some(Action::Delete),
                _ => None,
            };
            if ok
                && len_u16 > 0
                && let Some(action) = action
            {
                let a = start_u16 as usize;
                let b = a.saturating_add(len_u16 as usize);
                if b < to_char.len() {
                    let start = to_char[a];
                    let end = to_char[b];
                    if start < end {
                        let replacement = if action == Action::Replace {
                            let mut rep: PWSTR = null_mut();
                            let hr = unsafe { ((*(*err).vtbl).get_replacement)(err, &mut rep) };
                            if hr == S_OK { unsafe { take_co_string(rep) } } else { None }
                        } else {
                            None
                        };
                        out.push(Mistake { start, end, action, replacement });
                    }
                }
            }
            unsafe { release_com(err.cast()) };
        }
        unsafe { release_com(en.cast()) };
        out
    }

    /// Up to `limit` spelling suggestions for `word`.
    pub fn suggest(&self, word: &str, limit: usize) -> Vec<String> {
        if word.is_empty() || limit == 0 {
            return Vec::new();
        }
        let w = wide(word);
        let mut en: *mut IEnumString = null_mut();
        let hr = unsafe { ((*(*self.inner).vtbl).suggest)(self.inner, w.as_ptr(), &mut en) };
        if hr < 0 || en.is_null() {
            return Vec::new();
        }
        let out = unsafe { drain_enum_strings(en, limit) };
        unsafe { release_com(en.cast()) };
        out
    }

    /// Adds `word` to the user's Windows dictionary (persisted across apps).
    pub fn add(&self, word: &str) {
        if !word.is_empty() {
            let w = wide(word);
            unsafe { ((*(*self.inner).vtbl).add)(self.inner, w.as_ptr()) };
        }
    }

    /// Ignores `word` for the rest of this session.
    pub fn ignore(&self, word: &str) {
        if !word.is_empty() {
            let w = wide(word);
            unsafe { ((*(*self.inner).vtbl).ignore)(self.inner, w.as_ptr()) };
        }
    }
}

/// Builds a null-terminated UTF-16 buffer for Windows to check, replacing markup prefixes,
/// inline markers (`**`, `*`, `~~`, `__`) and URLs with spaces so they are never flagged.
/// The companion table maps every UTF-16 offset (plus the end sentinel) to its char index in `text`.
fn sanitize_for_check(text: &str) -> (Vec<u16>, Vec<usize>) {
    let mut utf16 = Vec::with_capacity(text.len() + 1);
    let mut to_char = Vec::with_capacity(text.len() + 1);
    let mut ci = 0usize;
    let mut buf = [0u16; 2];

    let push_spaces = |s: &str, ci: &mut usize, utf16: &mut Vec<u16>, to_char: &mut Vec<usize>| {
        for _ in s.chars() {
            utf16.push(b' ' as u16);
            to_char.push(*ci);
            *ci += 1;
        }
    };

    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            utf16.push(b'\n' as u16);
            to_char.push(ci);
            ci += 1;
        }
        let kind = markup::kind_of(line);
        let prefix_chars = kind.prefix_chars();
        let prefix_bytes = line.char_indices().nth(prefix_chars).map_or(line.len(), |(b, _)| b);
        push_spaces(&line[..prefix_bytes], &mut ci, &mut utf16, &mut to_char);
        let content = &line[prefix_bytes..];
        for (a, b, f) in markup::spans(content) {
            let piece = &content[a..b];
            if f.marker || f.url {
                push_spaces(piece, &mut ci, &mut utf16, &mut to_char);
            } else {
                for ch in piece.chars() {
                    for u in ch.encode_utf16(&mut buf) {
                        utf16.push(*u);
                        to_char.push(ci);
                    }
                    ci += 1;
                }
            }
        }
    }
    to_char.push(ci);
    utf16.push(0);
    (utf16, to_char)
}

fn byte_at(text: &str, ci: usize) -> usize {
    text.char_indices().nth(ci).map_or(text.len(), |(b, _)| b)
}

pub fn slice_chars(text: &str, start: usize, end: usize) -> &str {
    let a = byte_at(text, start);
    let b = byte_at(text, end);
    &text[a..b]
}

pub fn replace_chars(text: &str, start: usize, end: usize, with: &str) -> String {
    let a = byte_at(text, start);
    let b = byte_at(text, end);
    format!("{}{with}{}", &text[..a], &text[b..])
}

/// Removes a repeated word along with one adjacent space, returning the new text and caret index.
pub fn delete_repeated(text: &str, start: usize, end: usize) -> (String, usize) {
    let before = start.checked_sub(1).and_then(|i| text.chars().nth(i));
    let (from, to) = if before == Some(' ') { (start - 1, end) } else { (start, end) };
    (replace_chars(text, from, to, ""), from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_misspellings_and_maps_char_indices_through_markup_and_emoji() {
        let Some(checker) = Checker::new() else { return };
        // Non-BMP emoji (two UTF-16 code units, one Rust char) tests UTF-16 -> char mapping.
        let text = "**Saturday** 😀☕\n[ ] buy **tomatos**\nhttps://exampel.org/tyop";
        let mistakes = checker.check(text);
        let words: Vec<&str> = mistakes.iter().map(|m| slice_chars(text, m.start, m.end)).collect();
        assert_eq!(words, vec!["tomatos"]);
        let suggestions = checker.suggest("tomatos", 5);
        assert!(suggestions.iter().any(|s| s.eq_ignore_ascii_case("tomatoes")), "got {suggestions:?}");
    }

    #[test]
    fn detects_repeated_words() {
        let Some(checker) = Checker::new() else { return };
        let text = "Pick up the the bread";
        let mistakes = checker.check(text);
        assert!(mistakes.iter().any(|m| m.action == Action::Delete && slice_chars(text, m.start, m.end) == "the"), "got {mistakes:?}");
    }

    #[test]
    fn clean_sample_note_has_no_mistakes() {
        let Some(checker) = Checker::new() else { return };
        let sample = "**Saturday market**\n[x] Sourdough\n[ ] Leeks, two bunches\n[ ] *Ask about* the quince\n• Pay back Sam £12\n~~Return the crate~~\nhttps://example.org/stalls";
        let mistakes = checker.check(sample);
        let words: Vec<&str> = mistakes.iter().map(|m| slice_chars(sample, m.start, m.end)).collect();
        assert!(words.is_empty(), "unexpected mistakes: {words:?}");
    }

    #[test]
    fn ignore_clears_a_word_for_the_session() {
        let Some(checker) = Checker::new() else { return };
        let text = "check zqxjvkword here";
        assert_eq!(checker.check(text).len(), 1);
        checker.ignore("zqxjvkword");
        assert!(checker.check(text).is_empty());
    }

    #[test]
    fn replace_and_delete_preserve_surrounding_text() {
        assert_eq!(replace_chars("buy **tomatos** now", 6, 13, "tomatoes"), "buy **tomatoes** now");
        assert_eq!(delete_repeated("buy the the milk", 8, 11), ("buy the milk".into(), 7));
    }
}
