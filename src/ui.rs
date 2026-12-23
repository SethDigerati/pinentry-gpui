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

//! GPUI dialog view and the dialog service that opens prompt windows
//! on behalf of the protocol thread.

use crate::agentctx::AgentContext;
use crate::config::UiConfig;
use crate::prompt::{PromptKind, PromptRequest, PromptResult};
use gpui::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, Global, InteractiveElement,
    IntoElement, KeyDownEvent, ParentElement, Render, StatefulInteractiveElement, Styled, Window,
    WindowBounds, WindowHandle,
    WindowOptions, div, px, relative, rgba, size, svg,
};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

/// Padlock glyph shown next to the description, like upstream's icon.
const KEY_SVG: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\"><path fill-rule=\"evenodd\" d=\"M7.6 11.5 V10 a4.4 4.4 0 0 1 8.8 0 V11.5 h-2.4 V10 a2 2 0 0 0 -4 0 V11.5 Z M5 12.5 a2 2 0 0 1 2-2 h10 a2 2 0 0 1 2 2 v6 a2 2 0 0 1 -2 2 H7 a2 2 0 0 1 -2-2 Z M12 13.4 m-1.7 0 a1.7 1.7 0 1 0 3.4 0 a1.7 1.7 0 1 0 -3.4 0 Z M11.2 15.2 h1.6 l.55 3.6 h-2.7 Z\"/></svg>";

/// Default component sizes (multiplied by `font_scale` where textual).
const BODY_FONT_PX: f32 = 13.0;
const SMALL_FONT_PX: f32 = 11.0;
const LABEL_FONT_PX: f32 = 9.0;
const BUTTON_FONT_PX: f32 = 11.0;
const CONTEXT_PAD_PX: f32 = 5.0;
const CONTEXT_GAP_PX: f32 = 2.0;
const CONTEXT_FIELD_GAP_PX: f32 = 5.0;
const BUTTON_PAD_X_PX: f32 = 6.0;
const BUTTON_PAD_Y_PX: f32 = 2.0;
/// GPUI's default line height is the golden ratio.
const LINE_HEIGHT_EM: f32 = 1.618;
/// Small allowance so rounding never clips the last row.
const HEIGHT_SLACK_PX: f32 = 8.0;
/// Hard ceiling for the automatically grown height.
const MAX_WINDOW_HEIGHT_PX: f32 = 1200.0;
/// Longest run of non-breaking characters before a wrap point is inserted.
const MAX_UNBROKEN_RUN: usize = 18;

fn with_alpha(color: u32, alpha: u8) -> u32 {
    (color & 0xffff_ff00) | alpha as u32
}

/// Insert zero-width break opportunities into long values (paths, URLs,
/// options) so every character can wrap inside the window. The text is
/// unchanged visually; only line breaking gets extra opportunities.
fn display_text(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + value.len() / 12);
    let mut run = 0usize;
    for ch in value.chars() {
        out.push(ch);
        if ch.is_whitespace() {
            run = 0;
        } else if matches!(
            ch,
            '/' | '\\' | '_' | '-' | '.' | ':' | '=' | '@' | ',' | ';' | '|' | '?' | '&'
        ) {
            out.push('\u{200b}');
            run = 0;
        } else {
            run += 1;
            if run >= MAX_UNBROKEN_RUN {
                out.push('\u{200b}');
                run = 0;
            }
        }
    }
    out
}

/// Approximate advance width of a glyph in ems, used only for window sizing.
fn char_advance_em(ch: char) -> f32 {
    if ch == ' ' || ch == '\t' {
        0.28
    } else if ch.is_ascii_uppercase() {
        0.64
    } else if ch.is_ascii_digit() {
        0.58
    } else if matches!(
        ch,
        'i' | 'l' | 'j' | 't' | 'f' | 'r' | 'I' | '!' | '|' | '.' | ',' | ':' | ';' | '\''
            | '"' | '(' | ')' | '[' | ']' | '{' | '}' | '/' | '\\' | '-' | '_'
    ) {
        0.34
    } else if ch.is_ascii() {
        0.53
    } else if (ch as u32) >= 0x2e80 {
        1.0
    } else {
        0.58
    }
}

/// Estimate how many visual lines `text` occupies in `avail_w` pixels by
/// simulating greedy word wrapping (breaking oversized words by character).
fn estimated_lines(text: &str, avail_w: f32, font_px: f32) -> f32 {
    if text.is_empty() || avail_w <= 1.0 || font_px <= 1.0 {
        return 0.0;
    }
    let mut total = 0.0;
    for paragraph in text.split('\n') {
        let mut lines = 1.0;
        let mut line_w = 0.0f32;
        for word in paragraph.split_whitespace() {
            let word_w: f32 = word.chars().map(|c| char_advance_em(c) * font_px).sum();
            let space_w = if line_w > 0.0 {
                0.28 * font_px
            } else {
                0.0
            };
            if line_w > 0.0 && line_w + space_w + word_w > avail_w {
                lines += 1.0;
                line_w = 0.0;
            }
            if word_w > avail_w {
                for ch in word.chars() {
                    let w = char_advance_em(ch) * font_px;
                    if line_w > 0.0 && line_w + w > avail_w {
                        lines += 1.0;
                        line_w = 0.0;
                    }
                    line_w += w;
                }
            } else {
                line_w += if line_w > 0.0 { space_w } else { 0.0 } + word_w;
            }
        }
        total += lines;
    }
    total
}

/// Compute the window height needed to show the whole dialog, never less
/// than the configured height and never more than the maximum.
fn estimate_window_height(cfg: &UiConfig, req: &PromptRequest, ctx: &AgentContext) -> f32 {
    let scale = cfg.font_scale;
    let body_px = BODY_FONT_PX * scale;
    let small_px = SMALL_FONT_PX * scale;
    let label_px = LABEL_FONT_PX * scale;
    let body_line = body_px * LINE_HEIGHT_EM;
    let small_line = small_px * LINE_HEIGHT_EM;
    let label_line = label_px * LINE_HEIGHT_EM;
    let gap = cfg.gap_px;
    let inner_w = (cfg.width_px - 2.0 * cfg.padding_px - 2.0).max(60.0);
    let mut height = 2.0 * cfg.padding_px;
    let mut blocks = 0usize;

    if !req.description.is_empty() {
        let desc_w = if cfg.show_icon {
            inner_w - cfg.icon_size_px - gap
        } else {
            inner_w
        };
        let text_h = estimated_lines(&req.description, desc_w.max(40.0), body_px) * body_line;
        height += if cfg.show_icon {
            text_h.max(cfg.icon_size_px)
        } else {
            text_h
        };
        blocks += 1;
    }

    if !ctx.is_empty() {
        // Each field is its own box: CONTEXT_PAD_PX per side + 1px border.
        let box_inner_w =
            (inner_w - 2.0 * CONTEXT_PAD_PX - 2.0).max(40.0);
        let mut fields = 0usize;
        for value in [&ctx.command, &ctx.purpose, &ctx.conversation]
            .into_iter()
            .flatten()
        {
            let value_lines = estimated_lines(value, box_inner_w, small_px);
            height += 2.0 * CONTEXT_PAD_PX
                + 2.0
                + label_line
                + CONTEXT_GAP_PX
                + value_lines * small_line;
            fields += 1;
        }
        if fields > 1 {
            height += (fields as f32 - 1.0) * CONTEXT_FIELD_GAP_PX;
        }
        blocks += 1;
    }

    if !req.error.is_empty() {
        height += estimated_lines(&req.error, inner_w, body_px) * body_line;
        blocks += 1;
    }

    if req.kind == PromptKind::GetPin {
        height += 2.0 * cfg.field_py + 2.0 + body_line;
        blocks += 1;
        // Prompt label and entry field share the row; assume at worst
        // half the width for the label.
        let prompt_lines = estimated_lines(&req.prompt, (inner_w * 0.5).max(40.0), body_px);
        if prompt_lines > 1.0 {
            height += (prompt_lines - 1.0) * body_line;
        }
        if req.quality_label.is_some() {
            height += small_line.max(8.0);
            blocks += 1;
        }
    }

    if let Some(hint) = &req.constraints_hint {
        height += estimated_lines(hint, inner_w, small_px) * small_line;
        blocks += 1;
    }

    // Button row: BUTTON_PAD_Y_PX vertical padding, 1px border, button text.
    height += BUTTON_FONT_PX * scale * LINE_HEIGHT_EM + 2.0 * BUTTON_PAD_Y_PX + 2.0;
    blocks += 1;

    if blocks > 1 {
        height += (blocks as f32 - 1.0) * gap;
    }
    height += HEIGHT_SLACK_PX;

    let base = cfg.height_px
        + if req.quality_label.is_some() {
            cfg.quality_extra_px
        } else {
            0.0
        };
    height
        .max(base)
        .min(MAX_WINDOW_HEIGHT_PX.max(base))
}



/// Local passphrase-quality estimate in 0..=100. Displayed only; this
/// mirrors upstream's informational quality bar without requiring the
/// QUALITY agent inquiry (see README, "Known limitations").
fn estimate_quality(pin: &str) -> i32 {
    let len = pin.chars().count();
    if len == 0 {
        return 0;
    }
    let mut classes = 0;
    let mut has = [false; 4];
    for c in pin.chars() {
        let idx = if c.is_ascii_lowercase() {
            0
        } else if c.is_ascii_uppercase() {
            1
        } else if c.is_ascii_digit() {
            2
        } else {
            3
        };
        if !has[idx] {
            has[idx] = true;
            classes += 1;
        }
    }
    let mut score: i32 = 0;
    if len >= 8 {
        score += 30;
    }
    if len >= 12 {
        score += 20;
    }
    if len >= 16 {
        score += 10;
    }
    score += classes * 10;
    if len < 4 {
        score -= 40;
    }
    if pin.chars().all(|c| c == pin.chars().next().unwrap_or(' ')) {
        score -= 50;
    }
    score.clamp(0, 100)
}

fn quality_color(score: i32) -> u32 {
    if score < 35 {
        0xd23b3bff
    } else if score < 65 {
        0xe8a33dff
    } else {
        0x3da35dff
    }
}

fn char_insert(s: &mut String, at: usize, ch: char) {
    let byte = s
        .char_indices()
        .nth(at)
        .map(|(b, _)| b)
        .unwrap_or_else(|| s.len());
    s.insert(byte, ch);
}

fn char_remove(s: &mut String, at: usize) {
    if let Some((byte, ch)) = s.char_indices().nth(at) {
        s.replace_range(byte..byte + ch.len_utf8(), "");
    }
}

fn char_truncate(s: &mut String, keep: usize) {
    let byte = s
        .char_indices()
        .nth(keep)
        .map(|(b, _)| b)
        .unwrap_or_else(|| s.len());
    s.truncate(byte);
}

/// One pinentry dialog.
pub struct PinentryView {
    req: PromptRequest,
    focus_handle: FocusHandle,
    pin: Zeroizing<String>,
    cursor: usize,
    first_pin: Option<Zeroizing<String>>,
    repeating: bool,
    local_error: String,
    done: bool,
    cfg: UiConfig,
    ctx: AgentContext,
}

impl PinentryView {
    fn new(
        req: PromptRequest,
        focus_handle: FocusHandle,
        cfg: UiConfig,
        ctx: AgentContext,
        _cx: &mut Context<Self>,
    ) -> Self {
        Self {
            req,
            focus_handle,
            pin: Zeroizing::new(String::new()),
            cursor: 0,
            first_pin: None,
            repeating: false,
            local_error: String::new(),
            done: false,
            cfg,
            ctx,
        }
    }

    fn finish(&mut self, result: PromptResult, window: &mut Window) {
        if self.done {
            return;
        }
        self.done = true;
        let _ = self.req.responder.send(result);
        window.remove_window();
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.req.kind {
            PromptKind::GetPin => {
                if self.req.repeat_prompt.is_some() && !self.repeating {
                    self.first_pin = Some(std::mem::take(&mut *self.pin).into());
                    self.pin.clear();
                    self.cursor = 0;
                    self.repeating = true;
                    self.local_error.clear();
                    cx.notify();
                    return;
                }
                if self.repeating {
                    let first = self.first_pin.take().unwrap_or_default();
                    if *self.pin == *first {
                        let pin = std::mem::take(&mut *self.pin).into();
                        self.finish(PromptResult::Pin { pin, repeated: true }, window);
                    } else {
                        self.local_error = "Passphrases don't match.".to_string();
                        self.pin.clear();
                        self.cursor = 0;
                        self.repeating = false;
                        cx.notify();
                    }
                    return;
                }
                let pin = std::mem::take(&mut *self.pin).into();
                self.finish(PromptResult::Pin { pin, repeated: false }, window);
            }
            PromptKind::Confirm | PromptKind::Message => {
                self.finish(PromptResult::Confirmed, window);
            }
        }
    }

    fn cancel(&mut self, window: &mut Window) {
        self.finish(PromptResult::Cancelled, window);
    }

    fn escape(&mut self, window: &mut Window) {
        match self.req.kind {
            PromptKind::Message => self.finish(PromptResult::Confirmed, window),
            _ => self.cancel(window),
        }
    }

    fn insert_text(&mut self, text: &str) {
        for ch in text.chars() {
            if ch.is_control() {
                continue;
            }
            char_insert(&mut self.pin, self.cursor, ch);
            self.cursor += 1;
        }
        if !self.local_error.is_empty() {
            self.local_error.clear();
        }
    }

    fn on_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &ev.keystroke;
        let m = &ks.modifiers;
        match ks.key.as_str() {
            "enter" => {
                self.submit(window, cx);
                return;
            }
            "escape" => {
                self.escape(window);
                return;
            }
            "backspace" => {
                if self.cursor > 0 {
                    char_remove(&mut self.pin, self.cursor - 1);
                    self.cursor -= 1;
                }
            }
            "delete" => {
                char_remove(&mut self.pin, self.cursor);
            }
            "left" => {
                self.cursor = self.cursor.saturating_sub(1);
            }
            "right" => {
                let max = self.pin.chars().count();
                if self.cursor < max {
                    self.cursor += 1;
                }
            }
            "home" => self.cursor = 0,
            "end" => self.cursor = self.pin.chars().count(),
            _ if m.control && ks.key == "v" => {
                if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) {
                    self.insert_text(&text);
                }
            }
            _ if m.control && ks.key == "c" => {
                self.cancel(window);
                return;
            }
            _ if m.control && ks.key == "u" => {
                self.pin.clear();
                self.cursor = 0;
            }
            _ if m.control && ks.key == "w" => {
                while self.cursor > 0
                    && self
                        .pin
                        .chars()
                        .nth(self.cursor - 1)
                        .map(|c| c == ' ')
                        .unwrap_or(false)
                {
                    char_remove(&mut self.pin, self.cursor - 1);
                    self.cursor -= 1;
                }
                while self.cursor > 0
                    && self
                        .pin
                        .chars()
                        .nth(self.cursor - 1)
                        .map(|c| c != ' ')
                        .unwrap_or(false)
                {
                    char_remove(&mut self.pin, self.cursor - 1);
                    self.cursor -= 1;
                }
            }
            _ if m.control && ks.key == "a" => self.cursor = 0,
            _ if m.control && ks.key == "e" => self.cursor = self.pin.chars().count(),
            _ if m.control && ks.key == "k" => char_truncate(&mut self.pin, self.cursor),
            _ if !m.control && !m.alt && !m.platform && !m.function => {
                if let Some(text) = &ks.key_char {
                    self.insert_text(text);
                }
            }
            _ => {}
        }
        cx.notify();
    }

    fn masked_field(&self) -> String {
        let total = self.pin.chars().count();
        let mut s = String::new();
        for _ in 0..self.cursor {
            s.push('•');
        }
        s.push('|');
        for _ in self.cursor..total {
            s.push('•');
        }
        s
    }

    /// Render one agent-context field as its own labeled box, so command,
    /// purpose and conversation title are visually distinct.
    fn context_field(&self, label: &'static str, value: &str) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap(px(CONTEXT_GAP_PX))
            .p(px(CONTEXT_PAD_PX))
            .rounded_none()
            .border_1()
            .border_color(rgba(self.cfg.theme.border))
            .bg(rgba(self.cfg.theme.field_bg))
            .child(
                div()
                    .text_size(px(LABEL_FONT_PX * self.cfg.font_scale))
                    .text_color(rgba(with_alpha(self.cfg.theme.text, 0xb0)))
                    .child(label),
            )
            .child(
                div()
                    .w_full()
                    .whitespace_normal()
                    .text_size(px(SMALL_FONT_PX * self.cfg.font_scale))
                    .child(display_text(value)),
            )
    }

    fn button(
        &self,
        id: &'static str,
        label: String,
        primary: bool,
        cx: &mut Context<Self>,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> impl IntoElement {
        let bg = if primary {
            self.cfg.theme.primary_bg
        } else {
            self.cfg.theme.button_bg
        };
        let hover = if primary {
            self.cfg.theme.primary_hover
        } else {
            self.cfg.theme.button_hover
        };
        let fg = if primary { 0xffffffff } else { self.cfg.theme.text };
        div()
            .id(id)
            .px(px(BUTTON_PAD_X_PX))
            .py(px(BUTTON_PAD_Y_PX))
            .rounded_none()
            .text_size(px(BUTTON_FONT_PX * self.cfg.font_scale))
            .border_1()
            .border_color(rgba(self.cfg.theme.border))
            .bg(rgba(bg))
            .text_color(rgba(fg))
            .cursor_pointer()
            .hover(move |s| s.bg(rgba(hover)))
            .on_click(cx.listener(move |this, _ev, window, cx| on_click(this, window, cx)))
            .child(label)
    }
}

impl Drop for PinentryView {
    fn drop(&mut self) {
        if !self.done {
            let _ = self.req.responder.send(PromptResult::Cancelled);
        }
    }
}

impl Focusable for PinentryView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for PinentryView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut col = div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(self.cfg.gap_px))
            .p(px(self.cfg.padding_px))
            .bg(rgba(self.cfg.theme.bg))
            .text_color(rgba(self.cfg.theme.text))
            .text_size(px(BODY_FONT_PX * self.cfg.font_scale))
            .id("pinentry-root")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(|this, ev, window, cx| this.on_key_down(ev, window, cx)))
            .on_click(cx.listener(|this, _ev, window, cx| {
                this.focus_handle.focus(window, cx);
            }));

        if let Some(family) = &self.cfg.font_family {
            col = col.font_family(family.clone());
        }
        if !self.req.description.is_empty() {
            if self.cfg.show_icon {
                col = col.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_start()
                        .gap(px(self.cfg.gap_px))
                        .child(
                            svg()
                                .data(self.cfg.icon_svg.as_deref().unwrap_or(KEY_SVG))
                                .size(px(self.cfg.icon_size_px))
                                .text_color(rgba(self.cfg.theme.icon)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .whitespace_normal()
                                .child(display_text(&self.req.description)),
                        ),
                );
            } else {
                col = col.child(
                    div()
                        .w_full()
                        .whitespace_normal()
                        .child(display_text(&self.req.description)),
                );
            }
        }

        if !self.ctx.is_empty() {
            let mut ctx_col = div().flex().flex_col().gap(px(CONTEXT_FIELD_GAP_PX));
            if let Some(command) = &self.ctx.command {
                ctx_col = ctx_col.child(self.context_field("COMMAND", command));
            }
            if let Some(purpose) = &self.ctx.purpose {
                ctx_col = ctx_col.child(self.context_field("PURPOSE", purpose));
            }
            if let Some(conversation) = &self.ctx.conversation {
                ctx_col = ctx_col.child(self.context_field("CONVERSATION", conversation));
            }
            col = col.child(ctx_col);
        }

        let error_text = if !self.local_error.is_empty() {
            self.local_error.clone()
        } else {
            self.req.error.clone()
        };
        if !error_text.is_empty() {
            col = col.child(
                div()
                    .w_full()
                    .whitespace_normal()
                    .text_color(rgba(self.cfg.theme.error))
                    .child(display_text(&error_text)),
            );
        }

        if self.req.kind == PromptKind::GetPin {
            let label = if self.repeating {
                self.req
                    .repeat_prompt
                    .clone()
                    .unwrap_or_else(|| self.req.prompt.clone())
            } else {
                self.req.prompt.clone()
            };
            col = col.child(
                div().flex().flex_row().items_center().gap(px(self.cfg.gap_px)).child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .whitespace_normal()
                        .child(display_text(&label)),
                ).child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .border_1()
                        .border_color(rgba(self.cfg.theme.border))
                        .rounded_none()
                        .bg(rgba(self.cfg.theme.field_bg))
                        .px(px(self.cfg.field_px))
                        .py(px(self.cfg.field_py))
                        .child(div().child(self.masked_field())),
                ),
            );

            if let Some(qlabel) = &self.req.quality_label {
                let score = estimate_quality(&self.pin.clone());
                col = col.child(
                    div().flex().flex_row().items_center().gap(px(self.cfg.gap_px))
                        .child(div().text_size(px(SMALL_FONT_PX * self.cfg.font_scale)).child(qlabel.clone()))
                        .child(
                            div()
                                .flex_1()
                                .h_2()
                                .rounded_none()
                                .bg(rgba(self.cfg.theme.quality_track))
                                .child(
                                    div()
                                        .h_full()
                                        .rounded_none()
                                        .bg(rgba(quality_color(score)))
                                        .w(relative((score.max(0) as f32) / 100.0)),
                                ),
                        ),
                );
            }
        }

        if let Some(hint) = &self.req.constraints_hint {
            col = col.child(
                div()
                    .w_full()
                    .whitespace_normal()
                    .text_size(px(SMALL_FONT_PX * self.cfg.font_scale))
                    .child(display_text(hint)),
            );
        }

        let mut buttons = div().flex().flex_row().justify_end().gap(px(self.cfg.gap_px)).mt_auto();
        match self.req.kind {
            PromptKind::GetPin => {
                buttons = buttons.child(self.button(
                    "cancel",
                    self.req.cancel_text.clone(),
                    false,
                    cx,
                    |this, window, _cx| this.cancel(window),
                ));
                buttons = buttons.child(self.button(
                    "ok",
                    self.req.ok_text.clone(),
                    true,
                    cx,
                    |this, window, cx| this.submit(window, cx),
                ));
            }
            PromptKind::Confirm => {
                if !self.req.one_button {
                    buttons = buttons.child(self.button(
                        "cancel",
                        self.req.cancel_text.clone(),
                        false,
                        cx,
                        |this, window, _cx| this.cancel(window),
                    ));
                }
                if let Some(notok) = &self.req.notok_text {
                    let label = notok.clone();
                    buttons = buttons.child(self.button(
                        "notok",
                        label,
                        false,
                        cx,
                        |this, window, _cx| {
                            this.finish(PromptResult::NotConfirmed, window)
                        },
                    ));
                }
                buttons = buttons.child(self.button(
                    "ok",
                    self.req.ok_text.clone(),
                    true,
                    cx,
                    |this, window, cx| this.submit(window, cx),
                ));
            }
            PromptKind::Message => {
                buttons = buttons.child(self.button(
                    "ok",
                    self.req.ok_text.clone(),
                    true,
                    cx,
                    |this, window, cx| this.submit(window, cx),
                ));
            }
        }
        col = col.child(buttons);
        col
    }
}

/// Owns the request channel and the currently open dialog.
pub struct DialogService {
    req_rx: Receiver<PromptRequest>,
    active: Option<ActiveDialog>,
    disconnected: bool,
}

struct ActiveDialog {
    handle: WindowHandle<PinentryView>,
    deadline: Option<Instant>,
}

impl Global for DialogService {}

pub fn install(cx: &mut App, req_rx: Receiver<PromptRequest>) {
    cx.set_global(DialogService {
        req_rx,
        active: None,
        disconnected: false,
    });
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(40))
                .await;
            cx.update(tick);
        }
    })
    .detach();
}

fn tick(app: &mut App) {
    // Retire or time out the active dialog if there is one.
    let active = app.global_mut::<DialogService>().active.take();
    if let Some(act) = active {
        let expired = act.deadline.map(|d| Instant::now() >= d).unwrap_or(false);
        let valid = act.handle.update(app, |view, window, _cx| {
            if expired {
                view.finish(PromptResult::Cancelled, window);
            }
        });
        if valid.is_ok() && !expired {
            app.global_mut::<DialogService>().active = Some(act);
        }
    }

    // Open the next pending dialog.
    let has_active = app.global_mut::<DialogService>().active.is_some();
    if !has_active {
        let pending = {
            let service = app.global_mut::<DialogService>();
            match service.req_rx.try_recv() {
                Ok(req) => Some(req),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    service.disconnected = true;
                    None
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
            }
        };
        if let Some(req) = pending {
            open_dialog(app, req);
        }
    }

    let service = app.global_mut::<DialogService>();
    if service.disconnected && service.active.is_none() {
        app.quit();
    }
}

fn open_dialog(app: &mut App, req: PromptRequest) {
    let deadline = req.timeout.map(|t| Instant::now() + t);
    let fallback_responder = req.responder.clone();
    let cfg = UiConfig::load();
    let ctx = AgentContext::load();
    let win_w = cfg.width_px;
    let win_h = estimate_window_height(&cfg, &req, &ctx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::centered(size(px(win_w), px(win_h)), app)),
        focus: true,
        show: true,
        app_id: Some("pinentry-gpui".to_string()),
        // Force the computed size as a minimum too: a compositor rule such as
        // Sway's `for_window [title="Pinentry"] resize set 400 200` would
        // otherwise shrink the dialog below its content. xdg-shell requires
        // the compositor to honor the minimum size.
        window_min_size: Some(size(px(win_w), px(win_h))),
        ..Default::default()
    };
    let result = app.open_window(options, |window, cx| {
        window.set_window_title(&req.title);
        let focus_handle = cx.focus_handle();
        let view: Entity<PinentryView> =
            cx.new(|cx| PinentryView::new(req, focus_handle, cfg, ctx, cx));
        let fh = view.read(cx).focus_handle.clone();
        // Keep the original title: sway matches floating rules on it.
        fh.focus(window, cx);
        view
    });
    match result {
        Ok(handle) => {
            app.global_mut::<DialogService>().active = Some(ActiveDialog { handle, deadline });
        }
        Err(_) => {
            let _ = fallback_responder.send(PromptResult::Cancelled);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prompt::{PromptKind, PromptRequest};
    use std::sync::mpsc;

    fn base_req() -> PromptRequest {
        let (tx, _rx) = mpsc::channel();
        PromptRequest {
            kind: PromptKind::GetPin,
            title: "Pinentry".to_string(),
            description: "Enter passphrase".to_string(),
            prompt: "Passphrase:".to_string(),
            error: String::new(),
            repeat_prompt: None,
            quality_label: None,
            ok_text: "OK".to_string(),
            cancel_text: "Cancel".to_string(),
            notok_text: None,
            one_button: false,
            timeout: None,
            constraints_hint: None,
            responder: tx,
        }
    }

    fn ctx_with(command: &str, purpose: &str, conversation: Option<&str>) -> AgentContext {
        AgentContext {
            command: Some(command.to_string()),
            purpose: Some(purpose.to_string()),
            conversation: conversation.map(str::to_string),
        }
    }

    #[test]
    fn fits_short_dialog_at_configured_height() {
        let cfg = UiConfig::default();
        let req = base_req();
        let h = estimate_window_height(&cfg, &req, &AgentContext::default());
        assert!(h >= cfg.height_px);
        assert!(h <= MAX_WINDOW_HEIGHT_PX);
    }

    #[test]
    fn long_context_grows_window_and_caps_at_max() {
        let cfg = UiConfig::default();
        let req = base_req();
        let long = "x".repeat(220);
        let ctx = ctx_with(&long, &long, Some(&long));
        let h = estimate_window_height(&cfg, &req, &ctx);
        assert!(h > cfg.height_px, "expected growth, got {h}");
        assert!(h <= MAX_WINDOW_HEIGHT_PX.max(cfg.height_px));

        let mut tiny = UiConfig::default();
        tiny.width_px = 340.0;
        tiny.font_scale = 1.5;
        let h2 = estimate_window_height(&tiny, &req, &ctx);
        assert!(h2 > h);
        assert!(h2 <= MAX_WINDOW_HEIGHT_PX.max(tiny.height_px));
    }

    #[test]
    fn snug_height_for_short_context() {
        let cfg = UiConfig::default();
        let req = base_req();
        let ctx = ctx_with(
            "gpg --detach-sign release.tar.gz",
            "sign the v0.2.0 release",
            Some("v0.2.0 release"),
        );
        let h = estimate_window_height(&cfg, &req, &ctx);
        assert!(h >= 260.0 && h <= 280.0, "expected snug height, got {h}");
    }

    #[test]
    fn plain_prompt_uses_configured_minimum() {
        let cfg = UiConfig::default();
        let req = base_req();
        let h = estimate_window_height(&cfg, &req, &AgentContext::default());
        assert_eq!(h, cfg.height_px);
    }

    #[test]
    fn taller_font_scales_need_more_height() {
        let req = base_req();
        let ctx = ctx_with("gpg --detach-sign release.tar.gz", "sign release", None);
        // A low base height keeps the estimate above the configured floor.
        let mut normal_cfg = UiConfig::default();
        normal_cfg.height_px = 100.0;
        let normal = estimate_window_height(&normal_cfg, &req, &ctx);
        let mut big = normal_cfg.clone();
        big.font_scale = 1.5;
        let scaled = estimate_window_height(&big, &req, &ctx);
        assert!(normal > 100.0);
        assert!(scaled > normal);
    }

    #[test]
    fn display_text_adds_break_opportunities_only() {
        let value = "gpg --detach-sign /very/long/path/with_many_parts/release.tar.gz";
        let display = display_text(value);
        assert!(display.contains('\u{200b}'));
        assert_eq!(display.replace('\u{200b}', ""), value);
        assert_eq!(display_text("sign"), "sign");
    }

    #[test]
    fn estimated_lines_scales_and_handles_newlines() {
        assert_eq!(estimated_lines("", 300.0, 14.0), 0.0);
        assert_eq!(estimated_lines("hi", 300.0, 14.0), 1.0);
        assert_eq!(estimated_lines("a\nb\nc", 300.0, 14.0), 3.0);
        let long = "x".repeat(200);
        let narrow = estimated_lines(&long, 100.0, 14.0);
        let wide = estimated_lines(&long, 400.0, 14.0);
        assert!(narrow > wide);
    }
}
