// pinentry-gpui - a native GPUI pinentry for Wayland
// Copyright (C) 2026 Seth Digerati
//
// This file is part of pinentry-gpui.
//
// pinentry-gpui is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// pinentry-gpui is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with pinentry-gpui.  If not, see <https://www.gnu.org/licenses/>.

//! Assuan percent-codec, pinentry state, and OPTION handling.
//!
//! Error numbers on the wire are gpg-error values with the PINENTRY
//! source (5) in the top byte, matching upstream pinentry: the text
//! after the number is the gpg-error string for the code.

/// `ERR <n> Operation cancelled <Pinentry>` (GPG_ERR_CANCELED, source PINENTRY).
pub const ERR_CANCELLED: u32 = (5 << 24) | 99;
/// `ERR <n> Not confirmed <Pinentry>` (GPG_ERR_NOT_CONFIRMED, source PINENTRY).
pub const ERR_NOT_CONFIRMED: u32 = (5 << 24) | 114;
/// `ERR <n> Unknown option <Pinentry>` (GPG_ERR_UNKNOWN_OPTION, source PINENTRY).
pub const ERR_UNKNOWN_OPTION: u32 = (5 << 24) | 174;
/// `ERR <n> IPC parameter error <Pinentry>` (GPG_ERR_ASS_PARAMETER, source PINENTRY).
pub const ERR_PARAM: u32 = (5 << 24) | 280;
/// `ERR <n> Unknown IPC command <User defined source 1>`.
pub const ERR_UNKNOWN_CMD: u32 = (32 << 24) | 275;

/// Percent-decode an Assuan argument. Invalid `%` sequences are kept
/// literally, matching upstream tolerance. The result is interpreted
/// as UTF-8 with lossy replacement.
pub fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (
                hex_val(bytes[i + 1]),
                hex_val(bytes[i + 2]),
            ) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Percent-encode a data line (the `D` response for GETPIN).
/// Encodes `%`, CR, LF, control characters, DEL, and non-ASCII bytes.
pub fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for &b in input.as_bytes() {
        if b == b'%'
            || b == b'\r'
            || b == b'\n'
            || b < 0x20
            || b == 0x7f
            || b >= 0x80
        {
            out.push_str(&format!("%{:02X}", b));
        } else {
            out.push(b as char);
        }
    }
    out
}

/// Strip keyboard-accelerator marking from a label: `_x` becomes `x`
/// (the accelerator itself is not acted on), `__` becomes `_`, and a
/// trailing lone `_` is dropped.
pub fn clean_accelerator(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars();
    while let Some(c) = chars.next() {
        if c == '_' {
            match chars.next() {
                Some(next) => out.push(next),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Mutable pinentry dialog state, mirroring upstream's `pinentry_t`.
#[derive(Debug, Default)]
pub struct State {
    pub description: String,
    pub title: Option<String>,
    pub prompt: Option<String>,
    pub error: String,
    pub ok: Option<String>,
    pub cancel: Option<String>,
    pub notok: Option<String>,
    pub repeat_prompt: Option<String>,
    pub quality_label: Option<String>,
    pub quality_tt: Option<String>,
    pub genpin_label: Option<String>,
    pub keyinfo: Option<String>,
    pub timeout_secs: Option<u64>,
    pub default_ok: Option<String>,
    pub default_cancel: Option<String>,
    pub default_notok: Option<String>,
    pub default_prompt: Option<String>,
    pub constraints_enforce: bool,
    pub constraints_hint_short: Option<String>,
    pub constraints_hint_long: Option<String>,
    pub constraints_error_title: Option<String>,
    pub formatted_passphrase: bool,
    pub formatted_passphrase_hint: Option<String>,
}

impl State {
    pub fn reset(&mut self) {
        *self = State::default();
    }

    pub fn effective_title(&self) -> String {
        match &self.title {
            Some(t) if !t.is_empty() => t.clone(),
            _ => "Pinentry".to_string(),
        }
    }

    pub fn effective_prompt(&self) -> String {
        let raw = self
            .prompt
            .clone()
            .or_else(|| self.default_prompt.clone())
            .unwrap_or_else(|| "Passphrase:".to_string());
        clean_accelerator(&raw)
    }

    pub fn effective_ok(&self) -> String {
        let raw = self
            .ok
            .clone()
            .or_else(|| self.default_ok.clone())
            .unwrap_or_else(|| "OK".to_string());
        clean_accelerator(&raw)
    }

    pub fn effective_cancel(&self) -> String {
        let raw = self
            .cancel
            .clone()
            .or_else(|| self.default_cancel.clone())
            .unwrap_or_else(|| "Cancel".to_string());
        clean_accelerator(&raw)
    }

    pub fn effective_notok(&self) -> Option<String> {
        let raw = self.notok.clone().or_else(|| self.default_notok.clone());
        raw.map(|r| clean_accelerator(&r))
    }

    /// Apply an OPTION command argument (already split from `OPTION`).
    /// Returns Err(ERR_UNKNOWN_OPTION) for names upstream rejects.
    pub fn apply_option(&mut self, arg: &str) -> Result<(), u32> {
        let (name, value) = match arg.split_once('=') {
            Some((n, v)) => (n, Some(percent_decode(v))),
            None => (arg, None),
        };
        let value = value.unwrap_or_default();
        match name {
            // Accepted and remembered where relevant; display/tty*
            // options are informational for a Wayland-native pinentry.
            "display" | "ttyname" | "ttytype" | "lc-ctype" | "lc-messages" | "lc-time"
            | "parent-wid" | "cursor" | "colors" | "ttyalert" | "no-grab" | "grab"
            | "allow-external-password-cache" => Ok(()),
            "timeout" => {
                self.timeout_secs = value.trim().parse::<u64>().ok().filter(|&s| s > 0);
                Ok(())
            }
            "default-ok" => {
                self.default_ok = Some(value);
                Ok(())
            }
            "default-cancel" => {
                self.default_cancel = Some(value);
                Ok(())
            }
            "default-notok" => {
                self.default_notok = Some(value);
                Ok(())
            }
            "default-prompt" => {
                self.default_prompt = Some(value);
                Ok(())
            }
            "constraints-enforce" => {
                self.constraints_enforce = true;
                Ok(())
            }
            "constraints-hint-short" => {
                self.constraints_hint_short = Some(value);
                Ok(())
            }
            "constraints-hint-long" => {
                self.constraints_hint_long = Some(value);
                Ok(())
            }
            "constraints-error-title" => {
                self.constraints_error_title = Some(value);
                Ok(())
            }
            "formatted-passphrase" => {
                self.formatted_passphrase = true;
                Ok(())
            }
            "formatted-passphrase-hint" => {
                self.formatted_passphrase_hint = Some(value);
                Ok(())
            }
            _ => Err(ERR_UNKNOWN_OPTION),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_percent_sequences() {
        assert_eq!(percent_decode("hello%20world"), "hello world");
        assert_eq!(percent_decode("%25"), "%");
        assert_eq!(percent_decode("%0d%0A"), "\r\n");
        assert_eq!(percent_decode("a%2fb"), "a/b");
        assert_eq!(percent_decode("%C3%A4"), "ä");
    }

    #[test]
    fn decode_tolerates_bad_percent() {
        assert_eq!(percent_decode("%ZZ"), "%ZZ");
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("%1"), "%1");
        assert_eq!(percent_decode("plain"), "plain");
    }

    #[test]
    fn encode_roundtrips() {
        for s in ["plain", "with space", "100% sure", "pässwörd", "\r\n"] {
            assert_eq!(percent_decode(&percent_encode(s)), s);
        }
        assert_eq!(percent_encode("a b"), "a b");
        assert_eq!(percent_encode("%"), "%25");
    }

    #[test]
    fn accelerator_cleaning() {
        assert_eq!(clean_accelerator("_OK"), "OK");
        assert_eq!(clean_accelerator(""), "");
        assert_eq!(clean_accelerator("a__b"), "a_b");
        assert_eq!(clean_accelerator("_"), "");
        assert_eq!(clean_accelerator("plain"), "plain");
    }

    #[test]
    fn options_accept_and_reject() {
        let mut st = State::default();
        assert!(st.apply_option("display=:0").is_ok());
        assert!(st.apply_option("no-grab").is_ok());
        assert!(st.apply_option("timeout=30").is_ok());
        assert_eq!(st.timeout_secs, Some(30));
        assert!(st.apply_option("timeout=0").is_ok());
        assert_eq!(st.timeout_secs, None);
        assert_eq!(st.apply_option("bogus-option"), Err(ERR_UNKNOWN_OPTION));
        assert_eq!(st.apply_option(""), Err(ERR_UNKNOWN_OPTION));
    }

    #[test]
    fn defaults_and_title() {
        let st = State::default();
        assert_eq!(st.effective_title(), "Pinentry");
        assert_eq!(st.effective_ok(), "OK");
        assert_eq!(st.effective_cancel(), "Cancel");
        assert_eq!(st.effective_prompt(), "Passphrase:");
        assert_eq!(st.effective_notok(), None);
    }

    #[test]
    fn error_code_values() {
        // Verified against upstream pinentry-tty/gpg-error on this system.
        assert_eq!(ERR_CANCELLED, 83886179);
        assert_eq!(ERR_NOT_CONFIRMED, 83886194);
        assert_eq!(ERR_UNKNOWN_OPTION, 83886254);
        assert_eq!(ERR_PARAM, 83886360);
        assert_eq!(ERR_UNKNOWN_CMD, 536871187);
    }

    #[test]
    fn reset_clears_state() {
        let mut st = State::default();
        st.description = "x".into();
        st.error = "y".into();
        st.reset();
        assert_eq!(st.description, "");
        assert_eq!(st.error, "");
    }
}
