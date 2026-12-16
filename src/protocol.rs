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

//! Assuan protocol loop. Runs on its own thread: reads commands on
//! stdin, writes replies on stdout, and hands GETPIN/CONFIRM/MESSAGE
//! dialogs to the GPUI thread through a channel.

use crate::assuan::{
    ERR_CANCELLED, ERR_NOT_CONFIRMED, ERR_PARAM, ERR_UNKNOWN_CMD, ERR_UNKNOWN_OPTION, State,
    percent_decode, percent_encode,
};
use crate::prompt::{PromptKind, PromptRequest, PromptResult};
use std::io::{BufRead, BufReader, Write};
use std::sync::mpsc::Sender;
use std::time::Duration;

const VERSION: &str = "0.1.2";

type RequestSender = Sender<PromptRequest>;

fn err_line(code: u32, text: &str) -> String {
    format!("ERR {} {} <Pinentry>", code, text)
}

fn write_line(out: &mut impl Write, line: &str) {
    let _ = writeln!(out, "{}", line);
    let _ = out.flush();
}

pub fn run(requests: RequestSender) {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut reader = BufReader::new(stdin.lock());
    let mut out = std::io::BufWriter::new(stdout.lock());
    let mut state = State::default();

    write_line(
        &mut out,
        &format!("OK Pleased to meet you, process {}", std::process::id()),
    );

    let mut line = String::new();
    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => std::process::exit(0),
            Ok(_) => {}
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            continue;
        }
        let (cmd_raw, arg) = match trimmed.split_once(' ') {
            Some((c, a)) => (c, a),
            None => (trimmed, ""),
        };
        let cmd = cmd_raw.to_ascii_uppercase();

        match cmd.as_str() {
            "BYE" => {
                write_line(&mut out, "OK closing connection");
                std::process::exit(0);
            }
            "RESET" => {
                state.reset();
                write_line(&mut out, "OK");
            }
            "GETINFO" => {
                let what = arg.trim().to_ascii_lowercase();
                match what.as_str() {
                    "flavor" => {
                        write_line(&mut out, "D gpui");
                        write_line(&mut out, "OK");
                    }
                    "version" => {
                        write_line(&mut out, &format!("D {}", VERSION));
                        write_line(&mut out, "OK");
                    }
                    "pid" => {
                        write_line(&mut out, &format!("D {}", std::process::id()));
                        write_line(&mut out, "OK");
                    }
                    _ => write_line(&mut out, &err_line(ERR_PARAM, "IPC parameter error")),
                }
            }
            "OPTION" => match state.apply_option(arg) {
                Ok(()) => write_line(&mut out, "OK"),
                Err(code) => write_line(
                    &mut out,
                    &err_line(code, if code == ERR_UNKNOWN_OPTION {
                        "Unknown option"
                    } else {
                        "IPC parameter error"
                    }),
                ),
            },
            "SETDESC" => {
                state.description = percent_decode(arg);
                write_line(&mut out, "OK");
            }
            "SETTITLE" => {
                state.title = Some(percent_decode(arg));
                write_line(&mut out, "OK");
            }
            "SETPROMPT" => {
                state.prompt = Some(percent_decode(arg));
                write_line(&mut out, "OK");
            }
            "SETERROR" => {
                state.error = percent_decode(arg);
                write_line(&mut out, "OK");
            }
            "SETOK" => {
                state.ok = Some(percent_decode(arg));
                write_line(&mut out, "OK");
            }
            "SETNOTOK" => {
                state.notok = Some(percent_decode(arg));
                write_line(&mut out, "OK");
            }
            "SETCANCEL" => {
                state.cancel = Some(percent_decode(arg));
                write_line(&mut out, "OK");
            }
            "SETREPEAT" => {
                state.repeat_prompt = Some(percent_decode(arg));
                write_line(&mut out, "OK");
            }
            "SETQUALITYBAR" => {
                let label = percent_decode(arg);
                state.quality_label = Some(if label.is_empty() {
                    "Quality:".to_string()
                } else {
                    label
                });
                write_line(&mut out, "OK");
            }
            "SETQUALITYBAR_TT" => {
                state.quality_tt = Some(percent_decode(arg));
                write_line(&mut out, "OK");
            }
            "SETGENPIN" => {
                state.genpin_label = Some(percent_decode(arg));
                write_line(&mut out, "OK");
            }
            "SETGENPIN_TT" | "SETCAPSHINT" => {
                write_line(&mut out, "OK");
            }
            "SETKEYINFO" => {
                state.keyinfo = Some(percent_decode(arg));
                write_line(&mut out, "OK");
            }
            "SETTIMEOUT" => {
                state.timeout_secs = arg.trim().parse::<u64>().ok().filter(|&s| s > 0);
                write_line(&mut out, "OK");
            }
            "GETPIN" => {
                let (tx, rx) = std::sync::mpsc::channel();
                let req = build_request(&mut state, PromptKind::GetPin, false, tx);
                let result = send_and_wait(&requests, req, rx);
                match result {
                    PromptResult::Pin { mut pin, repeated } => {
                        if repeated {
                            write_line(&mut out, "S PIN_REPEATED");
                        }
                        if state.formatted_passphrase {
                            let stripped: String = pin
                                .chars()
                                .filter(|c| *c != ' ' && *c != '\u{00a0}')
                                .collect();
                            *pin = stripped;
                        }
                        if !pin.is_empty() {
                            write_line(&mut out, &format!("D {}", percent_encode(&pin)));
                        }
                        write_line(&mut out, "OK");
                    }
                    _ => write_line(
                        &mut out,
                        &err_line(ERR_CANCELLED, "Operation cancelled"),
                    ),
                }
            }
            "CONFIRM" => {
                let one_button = arg.split_whitespace().any(|a| a == "--one-button");
                let kind = if one_button {
                    PromptKind::Message
                } else {
                    PromptKind::Confirm
                };
                let (tx, rx) = std::sync::mpsc::channel();
                let req = build_request(&mut state, kind, one_button, tx);
                match send_and_wait(&requests, req, rx) {
                    PromptResult::Confirmed => write_line(&mut out, "OK"),
                    PromptResult::NotConfirmed => write_line(
                        &mut out,
                        &err_line(ERR_NOT_CONFIRMED, "Not confirmed"),
                    ),
                    _ => write_line(
                        &mut out,
                        &err_line(ERR_CANCELLED, "Operation cancelled"),
                    ),
                }
            }
            "MESSAGE" => {
                let (tx, rx) = std::sync::mpsc::channel();
                let req = build_request(&mut state, PromptKind::Message, true, tx);
                match send_and_wait(&requests, req, rx) {
                    PromptResult::Confirmed => write_line(&mut out, "OK"),
                    _ => write_line(
                        &mut out,
                        &err_line(ERR_CANCELLED, "Operation cancelled"),
                    ),
                }
            }
            _ => {
                let _ = writeln!(
                    out,
                    "ERR {} Unknown IPC command <User defined source 1>",
                    ERR_UNKNOWN_CMD
                );
                let _ = out.flush();
            }
        }
    }
}

fn build_request(
    state: &mut State,
    kind: PromptKind,
    one_button: bool,
    responder: Sender<PromptResult>,
) -> PromptRequest {
    let error = std::mem::take(&mut state.error);
    let constraints_hint = if state.constraints_enforce {
        state.constraints_hint_short.clone()
    } else {
        state.formatted_passphrase_hint.clone()
    };
    PromptRequest {
        kind,
        title: state.effective_title(),
        description: state.description.clone(),
        prompt: state.effective_prompt(),
        error,
        repeat_prompt: if kind == PromptKind::GetPin {
            state.repeat_prompt.clone()
        } else {
            None
        },
        quality_label: if kind == PromptKind::GetPin {
            state.quality_label.clone()
        } else {
            None
        },
        ok_text: state.effective_ok(),
        cancel_text: state.effective_cancel(),
        notok_text: if kind == PromptKind::Confirm && !one_button {
            state.effective_notok()
        } else {
            None
        },
        one_button,
        timeout: state.timeout_secs.map(Duration::from_secs),
        constraints_hint,
        responder,
    }
}

fn send_and_wait(
    requests: &RequestSender,
    req: PromptRequest,
    result_rx: std::sync::mpsc::Receiver<PromptResult>,
) -> PromptResult {
    if requests.send(req).is_err() {
        return PromptResult::Cancelled;
    }
    result_rx.recv().unwrap_or(PromptResult::Cancelled)
}
