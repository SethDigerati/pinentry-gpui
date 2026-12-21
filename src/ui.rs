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
    fn new(req: PromptRequest, focus_handle: FocusHandle, cfg: UiConfig, _cx: &mut Context<Self>) -> Self {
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
            ctx: AgentContext::load(),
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
            .px_3()
            .py_1()
            .rounded_sm()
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
            .text_size(px(14.0 * self.cfg.font_scale))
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
                        .child(div().child(self.req.description.clone())),
                );
            } else {
                col = col.child(div().child(self.req.description.clone()));
            }
        }

        if !self.ctx.is_empty() {
            let mut info = div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .p(px(6.0))
                .rounded_sm()
                .border_1()
                .border_color(rgba(self.cfg.theme.border))
                .bg(rgba(self.cfg.theme.field_bg))
                .text_size(px(12.0 * self.cfg.font_scale));
            if let Some(command) = &self.ctx.command {
                info = info.child(div().child(format!("Command: {command}")));
            }
            if let Some(purpose) = &self.ctx.purpose {
                info = info.child(div().child(format!("Purpose: {purpose}")));
            }
            if let Some(conversation) = &self.ctx.conversation {
                info = info.child(div().child(format!("Conversation: {conversation}")));
            }
            col = col.child(info);
        }

        let error_text = if !self.local_error.is_empty() {
            self.local_error.clone()
        } else {
            self.req.error.clone()
        };
        if !error_text.is_empty() {
            col = col.child(
                div()
                    
                    .text_color(rgba(self.cfg.theme.error))
                    .child(error_text),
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
                    div().child(label),
                ).child(
                    div()
                        .flex_1()
                        .border_1()
                        .border_color(rgba(self.cfg.theme.border))
                        .rounded_sm()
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
                        .child(div().text_size(px(12.0 * self.cfg.font_scale)).child(qlabel.clone()))
                        .child(
                            div()
                                .flex_1()
                                .h_2()
                                .rounded_sm()
                                .bg(rgba(self.cfg.theme.quality_track))
                                .child(
                                    div()
                                        .h_full()
                                        .rounded_sm()
                                        .bg(rgba(quality_color(score)))
                                        .w(relative((score.max(0) as f32) / 100.0)),
                                ),
                        ),
                );
            }
        }

        if let Some(hint) = &self.req.constraints_hint {
            col = col.child(div().text_size(px(12.0 * self.cfg.font_scale)).child(hint.clone()));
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
    let win_w = cfg.width_px;
    let win_h = cfg.height_px
        + if req.quality_label.is_some() {
            cfg.quality_extra_px
        } else {
            0.0
        };
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::centered(size(px(win_w), px(win_h)), app)),
        focus: true,
        show: true,
        app_id: Some("pinentry-gpui".to_string()),
        window_min_size: Some(size(px(340.0), px(200.0))),
        ..Default::default()
    };
    let result = app.open_window(options, |window, cx| {
        window.set_window_title(&req.title);
        let focus_handle = cx.focus_handle();
        let view: Entity<PinentryView> = cx.new(|cx| PinentryView::new(req, focus_handle, cfg, cx));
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
