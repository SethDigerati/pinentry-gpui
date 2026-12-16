# pinentry-gpui

A native passphrase dialog for GnuPG (`gpg-agent`) built with
[GPUI](https://github.com/zed-industries/zed) (via the `gpui-ce` crate) on
Wayland. It speaks the same Assuan protocol as `pinentry-qt`/`pinentry-gtk`
and presents a regular floating toplevel popup window — no Qt, no GTK, no
layer-shell overlay.

Licensed under the **GPL-3.0-or-later**. A small vendored copy of
`gpui_ce_linux` (Apache-2.0) is included under `vendor/`; see the note at
the bottom of this README.

## Features

- Full Assuan pinentry command set: `GETPIN` (masked entry, zeroized),
  `CONFIRM`, `MESSAGE`, `SETREPEAT` with in-dialog confirmation,
  `SETQUALITYBAR`, `SETERROR`, button-text overrides
  (`SETOK`/`SETNOTOK`/`SETCANCEL`), `GETINFO flavor|version|pid`, and the
  usual `OPTION`s (`timeout`, `ttyname`, `display`, `lc-*`, …)
- Passphrase held only in zeroizing memory; never written to the clipboard
  (paste-*in* with Ctrl+V is supported)
- Optional dark theme and padlock icon, both opt-in via environment
  (`PINENTRY_GPUI_THEME=dark`, `PINENTRY_GPUI_ICON=1`); off by default
- Single small binary, one process per prompt, no daemon, no network

## Requirements

- A Wayland compositor (developed and tested on Sway/wlroots)
- A Vulkan-capable GPU with a driver installed (GPUI renders via Vulkan)
- Runtime libraries: `fontconfig`, `freetype2`, `libxkbcommon`, `libxcb`,
  `wayland`, `vulkan-icd-loader`, `glibc`, `gcc-libs`

## Install

### Release tarball

Download the tarball for your architecture from the
[GitHub releases](https://github.com/SethDigerati/pinentry-gpui/releases),
unpack it, and place the binary somewhere on your `PATH` (e.g. `/usr/bin`
or `~/.local/bin`), along with `LICENSE`/`README.md` if you like.

### From source

```sh
cargo build --release --locked
install -Dm755 target/release/pinentry-gpui ~/.local/bin/pinentry-gpui
```

Requires a Rust toolchain supporting edition 2024 (Rust 1.85+).

### AUR

A package build definition is prepared under `packaging/aur/`; publication
to the AUR is pending AUR account availability.

## Setup

Point `gpg-agent` at it in `~/.gnupg/gpg-agent.conf`:

```conf
pinentry-program /usr/bin/pinentry-gpui
```

Then reload the agent:

```sh
gpgconf --kill agent
```

### Compositor rules (Sway example)

The window identifies itself with `app_id` `pinentry-gpui` and title
`Pinentry`, so a floating rule is easy:

```
for_window [app_id="pinentry-gpui"] floating enable, border normal, move position center, resize set 440 280, focus
```

Other wlroots compositors (Hyprland, river, labwc, wayfire) accept the
window as a normal toplevel; no compositor-specific APIs are used.

## Known limitations

- The passphrase quality bar uses a **local estimator**; the gpg-agent
  `QUALITY` inquiry is not used. The bar is informational only.
- `SETGENPIN` (suggested generated passphrase) is accepted but not shown.
- `OPTION constraints-*` hints are displayed, not enforced locally.
- Accelerators in button texts (`_x`) are stripped to plain text.

## Vendored `gpui_ce_linux` note

Some compositors (notably SwayFX) never send `wl_keyboard.keymap` events,
which makes stock `gpui_ce_linux` 0.3.0 panic on the first keyboard event.
`vendor/gpui_ce_linux` is that crate with a fallback that synthesizes an
evdev/pc105/us keymap via libxkbcommon when the compositor sends none.
It is wired in through `[patch.crates-io]` in the top-level `Cargo.toml`.

## License

GPL-3.0-or-later — see `LICENSE`. The vendored `gpui_ce_linux` under
`vendor/` is Apache-2.0; see `vendor/gpui_ce_linux/LICENSE-APACHE`.
