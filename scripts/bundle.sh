#!/bin/sh
# bundle.sh - assemble a self-contained release tree.
#
# Copies the binary plus the full non-glibc shared-library closure into
# a prefix-shaped tree, so the release tarball runs on any Wayland
# system with a GPU driver, without installing libraries.
#
# Usage: scripts/bundle.sh [BINARY] [OUTPUT_DIR]

set -eu

binary=${1:-target/release/pinentry-gpui}
out=${2:-dist}

if [ ! -x "$binary" ]; then
    echo "bundle: $binary is not executable (build it first)" >&2
    exit 1
fi

root="$out/pinentry-gpui-tree"
libdir="$root/lib/pinentry-gpui"

rm -rf "$root"
mkdir -p "$root/bin" "$libdir" "$root/share/doc/pinentry-gpui" "$root/share/applications"
install -Dm755 "$binary" "$root/bin/pinentry-gpui"

# Kept with the system: the C library and dynamic loader. The Vulkan
# driver stays external (it is hardware-specific, loaded via ICD
# manifests); the generic Vulkan *loader* is bundled below because GPUI
# dlopens libvulkan.so.1 at runtime, so ldd never reports it.
is_excluded() {
    case "$1" in
        libc.so.*|libm.so.*|libpthread.so.*|libdl.so.*|librt.so.*|libresolv.so.*|libutil.so.*)
            return 0 ;;
        ld-linux*|linux-vdso*)
            return 0 ;;
    esac
    return 1
}

collect() {
    ldd "$1" 2>/dev/null | while read -r line; do
        soname=$(printf '%s\n' "$line" | awk '{ print $1 }')
        soname=${soname##*/}
        path=$(printf '%s\n' "$line" | awk -F' => ' '{ print $2 }' | awk '{ print $1 }')
        case "$soname" in
            ''|*:*|ld-linux*) continue ;;
        esac
        is_excluded "$soname" && continue
        [ -f "$path" ] || continue
        if [ ! -e "$libdir/$soname" ]; then
            cp -L "$path" "$libdir/$soname"
            echo "bundled $soname"
        fi
    done
}

# Both GPUI (via ash) and wayland-client dlopen their libraries at
# runtime, so ldd never reports libvulkan.so.1 or libwayland-client.so.0.
# Bundle them (plus their own dependency closure, picked up by the loop
# below). The Vulkan driver/ICD libs stay external: they are hardware
# specific and resolved through the system's ICD manifests.
bundle_dlopen_libs() {
    for name in libvulkan.so.1 libwayland-client.so.0; do
        [ -e "$libdir/$name" ] && continue
        path=$(ldconfig -p 2>/dev/null | awk -v n="$name" '$1 == n && /=>/ { sub(/.*=> /, ""); print; exit }')
        if [ -z "$path" ] && [ -f "/usr/lib/$name" ]; then
            path="/usr/lib/$name"
        fi
        if [ -n "$path" ] && [ -f "$path" ]; then
            cp -L "$path" "$libdir/$name"
            echo "bundled $name"
        fi
    done
}

bundle_dlopen_libs

# Repeat until the closure is stable (dependencies of bundled libraries
# are bundled as well).
count=-1
while :; do
    now=$(find "$libdir" -maxdepth 1 -type f | wc -l)
    [ "$now" -eq "$count" ] && break
    count=$now
    collect "$root/bin/pinentry-gpui"
    for lib in "$libdir"/*; do
        [ -e "$lib" ] && collect "$lib"
    done
done

install -Dm644 LICENSE "$root/share/doc/pinentry-gpui/LICENSE"
install -Dm644 README.md "$root/share/doc/pinentry-gpui/README.md"
if [ -f pinentry-gpui.desktop ]; then
    install -Dm644 pinentry-gpui.desktop "$root/share/applications/pinentry-gpui.desktop"
fi

echo "bundle ready: $root ($(find "$libdir" -maxdepth 1 -type f | wc -l) libraries)"
