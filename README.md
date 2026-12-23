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
- Optional appearance customization via a config file: colors, font
  family/scale, spacing, default window size, and a user-supplied SVG
  icon (see [Customization](#customization))
- Agent context boxes: the command, purpose and optional conversation
  title are shown as separate labeled boxes above the prompt (see
  [Agent integration](#agent-integration)); the window grows to fit
  longer content up to 1200px tall
- Compact flat styling: square corners (no border radius) on every
  control, including buttons, input fields, boxes and the quality bar
- Self-contained release tarball: every non-glibc library is bundled, so
  installing needs nothing beyond a GPU driver
- Single small binary, one process per prompt, no daemon, no network

## Requirements

- A Wayland compositor (developed and tested on Sway/wlroots)
- A Vulkan-capable GPU with a driver installed (GPUI renders via Vulkan)
- Release tarball: only `glibc` (2.35+) and the Vulkan driver are
  external; all other libraries are bundled
- Source builds: `fontconfig`, `freetype2`, `libxkbcommon`, `libxcb`,
  `wayland`, `vulkan-icd-loader`, `glibc`, `gcc-libs`

## Install

### mise

[mise](https://mise.jdx.dev) can install it straight from the GitHub releases:

```sh
mise use -g github:SethDigerati/pinentry-gpui
```

Pin a version with `@0.2.0` if you prefer. Autodetection picks the tarball
for your OS and architecture.

### curl installer

```sh
curl -fsSL https://raw.githubusercontent.com/SethDigerati/pinentry-gpui/main/install.sh -o install.sh
sh install.sh
```

Installs the latest release into `~/.local` (override with
`PREFIX=/usr/local sh install.sh`). The script verifies the published
sha256 checksum before installing anything. Read it before running it;
`curl -fsSL … | sh` also works if you accept that trade-off.

### Release tarball

Download the tarball for your architecture from the
[GitHub releases](https://github.com/SethDigerati/pinentry-gpui/releases),
unpack it, and copy its contents into a prefix (the tree mirrors
`/usr/local`):

```sh
tar -xzf pinentry-gpui-*-x86_64-linux.tar.gz
cp -a pinentry-gpui-*/ /usr/local/   # or ~/.local/
```

### From source

```sh
cargo build --release --locked
install -Dm755 target/release/pinentry-gpui ~/.local/bin/pinentry-gpui
```

Requires a Rust toolchain supporting edition 2024 (Rust 1.85+). With mise
installed, `mise run install` does the same thing.

### AUR

A package build definition is prepared under `packaging/aur/`; publication
to the AUR is pending AUR account availability.

## Setup

Point `gpg-agent` at it in `~/.gnupg/gpg-agent.conf`:

```conf
pinentry-program /usr/bin/pinentry-gpui
```

Use the full path where you actually installed it (for example
`~/.local/bin/pinentry-gpui` after the curl installer).

Then reload the agent:

```sh
gpgconf --kill agent
```

### Compositor rules (Sway example)

The window identifies itself with `app_id` `pinentry-gpui` and title
`Pinentry`, so a floating rule is easy:

```
for_window [app_id="pinentry-gpui"] floating enable, border normal, move position center, focus
```

Other wlroots compositors (Hyprland, river, labwc, wayfire) accept the
window as a normal toplevel; no compositor-specific APIs are used.

## Agent integration

When an AI agent runs a command that may trigger this popup, it is
**required** by this project's policy to state the command and the purpose
of running it. The popup shows the command, the purpose and the optional
conversation title in separate labeled boxes above the prompt.

Use the wrapper from this repository. It writes the context where
`gpg-agent`'s child process can read it, because environment variables set
in the caller's shell never reach an already-running agent:

```sh
scripts/pinentry-context --purpose "sign the release tarball" \
    --conversation "v0.2.0 release" -- gpg --detach-sign file.tar.gz
```

| Source | Meaning |
|---|---|
| `--cmd TEXT` / `PINENTRY_GPUI_AGENT_CMD` | command being run |
| `--purpose TEXT` / `PINENTRY_GPUI_AGENT_PURPOSE` | why it is being run |
| `--conversation TITLE` / `PINENTRY_GPUI_CONVERSATION` | optional conversation title |

The wrapper stores the context in
`$XDG_RUNTIME_DIR/pinentry-gpui/context` (override with
`PINENTRY_GPUI_CONTEXT_FILE`) and removes it when the command exits. If no
context is supplied at all, the popup falls back to the nearest ancestor
process name, so it always says something about what asked. Values are
truncated and never logged.

For agent harnesses, add this rule to the project or global agent
instructions:

> Before running any command that may invoke pinentry (gpg, git signing,
> ssh-add), run it through `pinentry-context` with `--purpose` describing
> why, and `--conversation` when a conversation title exists.

## Customization

Appearance customization is optional and off by default: with no config
file, the popup uses the built-in light theme, is 560px wide, and sizes
its height to fit the content (minimum 200px). When the content
(description, agent context, error, prompt) needs more room, the window
grows taller automatically up to 1200px, so avoid forcing a fixed height
in compositor rules. Settings
are read from `$XDG_CONFIG_HOME/pinentry-gpui/config.conf` (fallback
`~/.config/pinentry-gpui/config.conf`), or from the absolute path in
`PINENTRY_GPUI_CONFIG`, when each prompt starts. The format is simple
`key = value` lines with `#` comments. Unknown or invalid entries are
ignored individually, so a bad config can never break a prompt.
Recognized environment variables (`PINENTRY_GPUI_THEME`,
`PINENTRY_GPUI_ICON`) override the file; since `gpg-agent` launches
pinentry, environment overrides belong in the agent's environment.

```conf
theme = dark
color_bg = #102030
color_primary_bg = #7a2ea0
font_family = Noto Sans
font_scale = 1.25
padding_px = 24
gap_px = 16
width_px = 640
height_px = 360
show_icon = true
icon_path = /absolute/path/to/icon.svg
```

Keys:

- `theme` — `light` (default) or `dark`, as the base palette.
- `color_bg`, `color_text`, `color_field_bg`, `color_border`,
  `color_error`, `color_button_bg`, `color_button_hover`,
  `color_primary_bg`, `color_primary_hover`, `color_quality_track`,
  `color_icon` — `#RRGGBB` or `#RRGGBBAA` (alpha is forced opaque).
  A text color that would be unreadable on its surface is rejected.
- `font_family` — an installed font family name; `font_scale` —
  0.8 to 1.5 (default 1.0).
- `padding_px` (4-32, default 10), `gap_px` (2-24, default 6),
  `field_px` (2-24, default 6), `field_py` (1-16, default 3),
  `icon_size_px` (16-64, default 24).
- `width_px` (340-1600, default 560), `height_px` (200-1200, default
  200; minimum height — the window grows past it to fit the content),
  `quality_extra_px` (0-200, default 50; added when the quality
  bar is shown). Compositor rules can still override the requested size.
- `show_icon` and `icon_path` — `icon_path` is an absolute path to an
  SVG file (max 256 KiB); anything invalid falls back to the built-in
  padlock. PNG/JPEG images and custom font files are not supported.

## Known limitations

- The passphrase quality bar uses a **local estimator**; the gpg-agent
  `QUALITY` inquiry is not used. The bar is informational only.
- `SETGENPIN` (suggested generated passphrase) is accepted but not shown.
- `OPTION constraints-*` hints are displayed, not enforced locally.
- Accelerators in button texts (`_x`) are stripped to plain text.
- Release tarballs bundle shared libraries instead of linking fully
  statically: the text stack's C libraries ship no static archives, and a
  musl-static binary could not load the system's glibc Vulkan driver. The
  GPU driver remains the only unavoidable external piece.

## Vendored `gpui_ce_linux` note

Some compositors (notably SwayFX) never send `wl_keyboard.keymap` events,
which makes stock `gpui_ce_linux` 0.3.0 panic on the first keyboard event.
`vendor/gpui_ce_linux` is that crate with a fallback that synthesizes an
evdev/pc105/us keymap via libxkbcommon when the compositor sends none.
It is wired in through `[patch.crates-io]` in the top-level `Cargo.toml`.

## License

GPL-3.0-or-later — see `LICENSE`. The vendored `gpui_ce_linux` under
`vendor/` is Apache-2.0; see `vendor/gpui_ce_linux/LICENSE-APACHE`.
