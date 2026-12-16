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

//! Types shared between the Assuan protocol thread and the GPUI view.

use std::time::Duration;
use zeroize::Zeroizing;

/// Which kind of dialog the user is being asked to interact with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptKind {
    /// Ask for a passphrase (GETPIN).
    GetPin,
    /// Ask for confirmation (CONFIRM).
    Confirm,
    /// Show a message (MESSAGE, or CONFIRM --one-button).
    Message,
}

/// Everything the view needs to render one prompt.
#[derive(Debug)]
pub struct PromptRequest {
    pub kind: PromptKind,
    pub title: String,
    pub description: String,
    pub prompt: String,
    pub error: String,
    pub repeat_prompt: Option<String>,
    /// Label for the quality bar; present when SETQUALITYBAR was used.
    pub quality_label: Option<String>,
    pub ok_text: String,
    pub cancel_text: String,
    /// Present only when SETNOTOK was used (three-button CONFIRM).
    pub notok_text: Option<String>,
    pub one_button: bool,
    pub timeout: Option<Duration>,
    /// Hint shown under the entry when constraints enforcement is on.
    pub constraints_hint: Option<String>,
    /// Channel back to the protocol thread for the prompt outcome.
    pub responder: std::sync::mpsc::Sender<PromptResult>,
}

/// The outcome of a prompt, sent back to the protocol thread.
pub enum PromptResult {
    /// User submitted a passphrase (possibly empty).
    Pin {
        pin: Zeroizing<String>,
        repeated: bool,
    },
    /// User pressed the affirmative button.
    Confirmed,
    /// User pressed the not-ok button (CONFIRM only).
    NotConfirmed,
    /// User cancelled (Esc, Cancel button, window close, timeout).
    Cancelled,
}
