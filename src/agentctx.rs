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

//! Caller context shown above the prompt: which command asked for the
//! passphrase and why. Agents are expected to provide it; when they do
//! not, the nearest ancestor process is reported instead.
//!
//! Sources, in order:
//! 1. Environment variables `PINENTRY_GPUI_AGENT_CMD`,
//!    `PINENTRY_GPUI_AGENT_PURPOSE`, `PINENTRY_GPUI_CONVERSATION`.
//! 2. A one-shot context file (`$XDG_RUNTIME_DIR/pinentry-gpui/context`,
//!    or `PINENTRY_GPUI_CONTEXT_FILE`) written by `scripts/pinentry-context`.
//!    This exists because `gpg-agent` may already be running, so a fresh
//!    environment variable in the caller's shell would never reach us.
//! 3. The nearest `/proc` ancestor that is not an agent or a shell.
//!
//! Nothing here is ever logged or written anywhere; values are displayed
//! once in the dialog and dropped with the process.

use std::fmt::Write as _;
use std::fs;
use std::path::PathBuf;

/// Longest displayed value, in characters.
const MAX_FIELD_CHARS: usize = 220;
/// Largest context file we are willing to read.
const MAX_FILE_BYTES: u64 = 8 * 1024;
/// How many ancestor processes to inspect for the fallback.
const MAX_ANCESTORS: usize = 8;

/// Context about the command that triggered the prompt.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AgentContext {
    pub command: Option<String>,
    pub purpose: Option<String>,
    pub conversation: Option<String>,
}

impl AgentContext {
    /// Resolve the context for this prompt from the environment, the
    /// one-shot context file, or the process tree, in that order.
    pub fn load() -> Self {
        let mut ctx = Self::default();
        ctx.apply_env();
        if ctx.command.is_none() && ctx.purpose.is_none() && ctx.conversation.is_none() {
            ctx.apply_file();
        }
        if ctx.command.is_none() {
            ctx.command = ancestor_command();
        }
        ctx
    }

    pub fn is_empty(&self) -> bool {
        self.command.is_none() && self.purpose.is_none() && self.conversation.is_none()
    }

    fn apply_env(&mut self) {
        let pairs = [
            ("PINENTRY_GPUI_AGENT_CMD", &mut self.command),
            ("PINENTRY_GPUI_AGENT_PURPOSE", &mut self.purpose),
            ("PINENTRY_GPUI_CONVERSATION", &mut self.conversation),
        ];
        for (key, slot) in pairs {
            if let Ok(value) = std::env::var(key) {
                if let Some(clean) = sanitize(&value) {
                    *slot = Some(clean);
                }
            }
        }
    }

    fn apply_file(&mut self) {
        let path = context_path();
        let Ok(meta) = fs::metadata(&path) else {
            return;
        };
        if meta.len() > MAX_FILE_BYTES {
            return;
        }
        let Ok(text) = fs::read_to_string(&path) else {
            return;
        };
        let parsed = parse_context(&text);
        // A context file from a finished command is stale: ignore it.
        if let Some(pid) = parsed.pid {
            if !process_alive(pid) {
                return;
            }
        }
        self.command = parsed.ctx.command;
        self.purpose = parsed.ctx.purpose;
        self.conversation = parsed.ctx.conversation;
    }
}

struct ParsedContext {
    ctx: AgentContext,
    pid: Option<u32>,
}

fn parse_context(text: &str) -> ParsedContext {
    let mut parsed = ParsedContext {
        ctx: AgentContext::default(),
        pid: None,
    };
    for line in text.lines().take(64) {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        match key {
            "cmd" => parsed.ctx.command = sanitize(value),
            "purpose" => parsed.ctx.purpose = sanitize(value),
            "conversation" => parsed.ctx.conversation = sanitize(value),
            "pid" => parsed.pid = value.trim().parse().ok(),
            _ => {}
        }
    }
    parsed
}

/// Path of the one-shot context file.
pub fn context_path() -> PathBuf {
    if let Ok(path) = std::env::var("PINENTRY_GPUI_CONTEXT_FILE") {
        if !path.is_empty() {
            return PathBuf::from(path);
        }
    }
    let runtime = std::env::var("XDG_RUNTIME_DIR")
        .ok()
        .filter(|dir| !dir.is_empty())
        .unwrap_or_else(|| format!("/run/user/{}", libc_getuid()));
    PathBuf::from(runtime).join("pinentry-gpui").join("context")
}

// getuid without a libc dependency of our own: read it from /proc.
fn libc_getuid() -> u32 {
    fs::metadata("/proc/self")
        .ok()
        .and_then(|meta| {
            use std::os::unix::fs::MetadataExt;
            Some(meta.uid())
        })
        .unwrap_or(0)
}

fn process_alive(pid: u32) -> bool {
    pid > 0 && PathBuf::from(format!("/proc/{pid}")).exists()
}

/// Best-effort: nearest ancestor process that is not an agent or shell.
fn ancestor_command() -> Option<String> {
    let mut pid = std::os::unix::process::parent_id();
    for _ in 0..MAX_ANCESTORS {
        if pid <= 1 {
            return None;
        }
        let comm = fs::read_to_string(format!("/proc/{pid}/comm"))
            .ok()
            .map(|c| c.trim().to_string())
            .unwrap_or_default();
        if !is_uninteresting(&comm) {
            let cmdline = fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
            let joined = cmdline
                .split(|byte| *byte == 0)
                .filter(|arg| !arg.is_empty())
                .map(|arg| String::from_utf8_lossy(arg).into_owned())
                .collect::<Vec<_>>()
                .join(" ");
            if let Some(clean) = sanitize(&joined) {
                return Some(clean);
            }
            if let Some(clean) = sanitize(&comm) {
                return Some(clean);
            }
        }
        let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        let rest = &stat[stat.rfind(')')? + 1..];
        pid = rest.split_whitespace().nth(1)?.parse().ok()?;
    }
    None
}

fn is_uninteresting(comm: &str) -> bool {
    matches!(
        comm,
        "gpg-agent"
            | "gpg-connect-agent"
            | "pinentry-gpui"
            | "pinentry"
            | "systemd"
            | "init"
            | "kthreadd"
    )
}

/// Keep printable text, collapse whitespace, cap the length.
pub fn sanitize(value: &str) -> Option<String> {
    let mut out = String::new();
    let mut last_space = false;
    for ch in value.chars() {
        let ch = if ch.is_control() { ' ' } else { ch };
        if ch == ' ' {
            if last_space {
                continue;
            }
            last_space = true;
        } else {
            last_space = false;
        }
        out.push(ch);
    }
    let out = out.trim();
    if out.is_empty() {
        return None;
    }
    if out.chars().count() > MAX_FIELD_CHARS {
        let mut truncated = String::new();
        for ch in out.chars().take(MAX_FIELD_CHARS) {
            let _ = truncated.push(ch);
        }
        let _ = write!(truncated, "…");
        Some(truncated)
    } else {
        Some(out.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_context_file() {
        let parsed = parse_context(
            "cmd = gpg --detach-sign file.tar.gz\npurpose = sign the release\nconversation = v0.2.0 release\npid = 424242\n",
        );
        assert_eq!(parsed.ctx.command.as_deref(), Some("gpg --detach-sign file.tar.gz"));
        assert_eq!(parsed.ctx.purpose.as_deref(), Some("sign the release"));
        assert_eq!(parsed.ctx.conversation.as_deref(), Some("v0.2.0 release"));
        assert_eq!(parsed.pid, Some(424242));
    }

    #[test]
    fn ignores_unknown_and_malformed_lines() {
        let parsed = parse_context("bogus line\ncmd = ok\nunknown = x\npid = not-a-number\n");
        assert_eq!(parsed.ctx.command.as_deref(), Some("ok"));
        assert_eq!(parsed.ctx.purpose, None);
        assert_eq!(parsed.pid, None);
    }

    #[test]
    fn sanitize_strips_controls_and_caps_length() {
        assert_eq!(sanitize("a\u{0}b\nc\td"), Some("a b c d".to_string()));
        assert_eq!(sanitize("   "), None);
        let long = "x".repeat(MAX_FIELD_CHARS + 50);
        let clean = sanitize(&long).unwrap();
        assert_eq!(clean.chars().count(), MAX_FIELD_CHARS + 1);
        assert!(clean.ends_with('…'));
    }

    #[test]
    fn sanitize_keeps_unicode() {
        assert_eq!(sanitize("signé ✓"), Some("signé ✓".to_string()));
    }

    #[test]
    fn empty_context_is_empty() {
        assert!(AgentContext::default().is_empty());
    }
}
