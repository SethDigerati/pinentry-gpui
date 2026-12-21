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

//! pinentry-gpui: a native GPUI pinentry for Wayland compositor
//! sessions (wlroots and compatible). Speaks the Assuan pinentry
//! protocol on stdin/stdout, like pinentry-qt and pinentry-gtk.

mod agentctx;
mod assuan;
mod config;
mod prompt;
mod protocol;
mod ui;

use gpui::QuitMode;

const VERSION_LINE: &str = "pinentry-gpui (pinentry) 0.2.0";

fn print_version() {
    println!("{}", VERSION_LINE);
    println!("Copyright (C) 2026 Seth Digerati");
    println!("License GPLv3+: GNU GPL version 3 or later <https://www.gnu.org/licenses/>");
    println!("This is free software: you are free to change and redistribute it.");
    println!("There is NO WARRANTY, to the extent permitted by law.");
}

fn print_help() {
    print_version();
    println!("Usage: pinentry-gpui [options] (-h for help)");
    println!();
    println!("Ask securely for a secret and print it to stdout.");
    println!("Options:");
    println!(" -d, --debug                Turn on debugging output");
    println!(" -D, --display DISPLAY      Set the Wayland display");
    println!(" -T, --ttyname FILE         Set the tty terminal node name");
    println!(" -N, --ttytype NAME         Set the tty terminal type");
    println!(" -C, --lc-ctype STRING      Set the tty LC_CTYPE value");
    println!(" -M, --lc-messages STRING   Set the tty LC_MESSAGES value");
    println!(" -o, --timeout SECS         Timeout waiting for input after this many seconds");
    println!(" -g, --no-global-grab       Grab keyboard only while window is focused");
    println!(" -W, --parent-wid           Parent window ID (for positioning)");
    println!();
    println!("Please report bugs to <https://github.com/SethDigerati/pinentry-gpui/issues>.");
}

/// Parse command line arguments in the style of upstream pinentry.
/// Returns true if the program should exit after handling the args.
fn handle_args() -> bool {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        match arg.as_str() {
            "--version" => {
                print_version();
                return true;
            }
            "--help" | "-h" => {
                print_help();
                return true;
            }
            "-d" | "--debug" | "-g" | "--no-global-grab" | "-W" | "--parent-wid" => {}
            "-D" | "--display" | "-T" | "--ttyname" | "-N" | "--ttytype" | "-C"
            | "--lc-ctype" | "-M" | "--lc-messages" | "-o" | "--timeout" => {
                i += 1;
                if i >= args.len() {
                    eprintln!("pinentry-gpui: option {} requires an argument", arg);
                    return true;
                }
            }
            other => {
                eprintln!("Unknown option: {}", other);
                eprintln!("Usage: pinentry-gpui [options] (-h for help)");
                std::process::exit(2);
            }
        }
        i += 1;
    }
    false
}

fn main() {
    if handle_args() {
        return;
    }
    if std::env::var_os("WAYLAND_DISPLAY").is_none_or(|v| v.is_empty()) {
        eprintln!("pinentry-gpui: WAYLAND_DISPLAY is not set");
        std::process::exit(1);
    }

    let (request_tx, request_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || protocol::run(request_tx));

    gpui_platform::application()
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx| {
            ui::install(cx, request_rx);
        });
}
