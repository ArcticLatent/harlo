#!/usr/bin/env bash
# Runs a command on a private desktop with the probe app open, for
# desktop-control tests:
#
#   tools/desktop/private.sh x11|wayland|umbriel|sway|kwin|hyprland COMMAND [ARGS...]
#
# x11 is an Xvfb display; wayland is a headless GNOME Shell with a virtual
# monitor; umbriel, sway and kwin are those compositors, headless; hyprland
# runs in a window of a headless kwin. In any case the desktop has its own
# session bus, accessibility bus and scratch HOME, and the command sees
# PROBE_PID, the probe app's process.
# On x11, HARLO_DESKTOP_WM names a window manager command to run too; on
# umbriel, sway and hyprland, HARLO_DESKTOP_RULES holds lines to add to the
# config; on umbriel and kwin, HARLO_DESKTOP_SCREENS is how many screens there
# are; and on sway, kwin and hyprland, HARLO_DESKTOP_SCALE is their scale.
#
# Everything runs in a sandbox with no input devices: a virtual keyboard or
# mouse made through /dev/uinput would reach the user's real desktop, not
# this one.
set -euo pipefail

# A screen of 1280x800 points, whatever its scale.
SCALE=${HARLO_DESKTOP_SCALE:-1}
WIDTH=$(awk "BEGIN { print 1280 * $SCALE }")
HEIGHT=$(awk "BEGIN { print 800 * $SCALE }")
export SCALE WIDTH HEIGHT

MODE=${1:?x11, wayland, umbriel, sway, kwin or hyprland}
shift
TOOLS=$(cd "$(dirname "$0")" && pwd)

if [ -z "${HARLO_DESKTOP_SANDBOX:-}" ]; then
  # The GPU is kept: Xvfb crashes without it.
  GPU=(--dev-bind-try /dev/dri /dev/dri)
  for device in /dev/nvidia*; do
    [ -e "$device" ] && GPU+=(--dev-bind "$device" "$device")
  done
  # A folder of its own for X11 sockets: the shared one is root's, which no X
  # server started in here takes for safe.
  exec bwrap --dev-bind / / --dev /dev "${GPU[@]}" --tmpfs /dev/input \
    --perms 1777 --tmpfs /tmp/.X11-unix \
    --setenv HARLO_DESKTOP_SANDBOX 1 bash "$0" "$MODE" "$@"
fi
if [ -e /dev/uinput ]; then
  echo "private.sh: /dev/uinput is reachable; refusing to run" >&2
  exit 1
fi

SCRATCH=$(mktemp -d "${TMPDIR:-/tmp}/harlo-desktop.XXXXXX")
# A Wayland socket's path must be short.
RUNTIME=$(mktemp -d /tmp/hd.XXXXXX)
chmod 700 "$RUNTIME"
mkdir -p "$SCRATCH"/{config,data,cache}
cleanup() { rm -rf "$SCRATCH" "$RUNTIME"; }
trap cleanup EXIT

export HOME=$SCRATCH XDG_CONFIG_HOME=$SCRATCH/config XDG_DATA_HOME=$SCRATCH/data \
  XDG_CACHE_HOME=$SCRATCH/cache XDG_RUNTIME_DIR=$RUNTIME \
  GDK_DEBUG=no-portals GSETTINGS_BACKEND=keyfile NO_AT_BRIDGE=0 \
  XA11Y_LINUX_INPUT_BACKEND=x11 XA11Y_LINUX_SCREENSHOT_BACKEND=x11
unset XAUTHORITY DISPLAY WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS AT_SPI_BUS_ADDRESS \
  UMBRIEL_SOCKET SWAYSOCK HYPRLAND_INSTANCE_SIGNATURE GNOME_SETUP_DISPLAY XDG_CURRENT_DESKTOP DESKTOP_SESSION XDG_SESSION_DESKTOP

case "$MODE" in
  x11)
    export XDG_SESSION_TYPE=x11 GDK_BACKEND=x11
    ;;
  wayland)
    export XDG_SESSION_TYPE=wayland XDG_CURRENT_DESKTOP=GNOME DESKTOP_SESSION=gnome
    ;;
  umbriel)
    export XDG_SESSION_TYPE=wayland XDG_CURRENT_DESKTOP=umbriel DESKTOP_SESSION=umbriel \
      WLR_BACKENDS=headless WLR_HEADLESS_OUTPUTS="${HARLO_DESKTOP_SCREENS:-1}"
    ;;
  sway)
    export XDG_SESSION_TYPE=wayland XDG_CURRENT_DESKTOP=sway \
      WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1
    ;;
  kwin)
    export XDG_SESSION_TYPE=wayland XDG_CURRENT_DESKTOP=KDE
    ;;
  hyprland)
    export XDG_SESSION_TYPE=wayland XDG_CURRENT_DESKTOP=Hyprland
    ;;
  *)
    echo "private.sh: x11, wayland, umbriel, sway, kwin or hyprland, not $MODE" >&2
    exit 2
    ;;
esac

# Fedora and Arch keep it in different folders.
for REGISTRY in /usr/libexec/at-spi2-registryd /usr/lib/at-spi2-registryd; do
  [ -x "$REGISTRY" ] && break
done
export TOOLS MODE REGISTRY
dbus-run-session -- bash -c '
  set -u
  # Waits for the socket of a display that is not $1, and names it.
  display() {
    for _ in $(seq 1 50); do
      SOCKET=$(find "$XDG_RUNTIME_DIR" -maxdepth 1 -type s -name "wayland-*" ! -name "${1:-none}" -printf "%f\n" | head -1)
      [ -n "$SOCKET" ] && { sleep 1; return; }
      sleep 0.2
    done
    echo "private.sh: $MODE did not start:" >&2
    tail -20 "$HOME/shell.log" >&2
    exit 1
  }
  python3 -I "$TOOLS/a11y_bus.py" >/dev/null 2>&1 &
  sleep 1
  "$REGISTRY" >/dev/null 2>&1 &
  if [ "$MODE" = x11 ]; then
    # A number no display has: some of their sockets are seen from every
    # sandbox, and programs would reach the other display by it.
    NUMBER=$((100 + RANDOM % 900))
    while grep -q "X11-unix/X$NUMBER$" /proc/net/unix; do NUMBER=$((NUMBER + 1)); done
    Xvfb ":$NUMBER" -screen 0 1280x800x24 -nolisten tcp >/dev/null 2>&1 &
    export DISPLAY=":$NUMBER"
    sleep 1
    if [ -n "${HARLO_DESKTOP_WM:-}" ]; then
      $HARLO_DESKTOP_WM >"$HOME/wm.log" 2>&1 &
      sleep 1
    fi
  elif [ "$MODE" = umbriel ]; then
    # A config of its own: a real one would start programs. The list of
    # shortcuts it opens with would swallow the first click.
    printf "[general]\nshow_cheatsheet = false\n%s\n" "${HARLO_DESKTOP_RULES:-}" >"$HOME/umbriel.toml"
    umbriel -c "$HOME/umbriel.toml" >"$HOME/shell.log" 2>&1 &
    display
    export WAYLAND_DISPLAY=$SOCKET UMBRIEL_SOCKET=$XDG_RUNTIME_DIR/umbriel-$SOCKET.sock GDK_BACKEND=wayland
    # Its XWayland, the only X server whose socket is in this sandbox.
    DISPLAY=$(find /tmp/.X11-unix -type s -name "X*" -printf ":%f\n" | tr -d X | head -1)
    export DISPLAY
  elif [ "$MODE" = sway ]; then
    printf "output * resolution ${WIDTH}x$HEIGHT scale $SCALE\n%s\n" "${HARLO_DESKTOP_RULES:-}" >"$HOME/sway.conf"
    sway -c "$HOME/sway.conf" >"$HOME/shell.log" 2>&1 &
    display
    SWAYSOCK=$(find "$XDG_RUNTIME_DIR" -maxdepth 1 -type s -name "sway-ipc.*" | head -1)
    export WAYLAND_DISPLAY=$SOCKET SWAYSOCK GDK_BACKEND=wayland
  elif [ "$MODE" = kwin ] || [ "$MODE" = hyprland ]; then
    kwin_wayland --virtual --width "$WIDTH" --height "$HEIGHT" \
      --scale "$([ "$MODE" = kwin ] && echo "$SCALE" || echo 1)" \
      --output-count "${HARLO_DESKTOP_SCREENS:-1}" >"$HOME/shell.log" 2>&1 &
    display
    export WAYLAND_DISPLAY=$SOCKET GDK_BACKEND=wayland
    if [ "$MODE" = hyprland ]; then
      # (Its config is a Lua program.)
      printf "hl.monitor({ output = \"\", mode = \"${WIDTH}x$HEIGHT\", position = \"0x0\", scale = $SCALE })\n%s\n" \
        "${HARLO_DESKTOP_RULES:-}" >"$HOME/hyprland.lua"
      Hyprland -c "$HOME/hyprland.lua" >"$HOME/shell.log" 2>&1 &
      display "$SOCKET"
      HYPRLAND_INSTANCE_SIGNATURE=$(find "$XDG_RUNTIME_DIR/hypr" -mindepth 1 -maxdepth 1 -type d -printf "%f\n" | head -1)
      export WAYLAND_DISPLAY=$SOCKET HYPRLAND_INSTANCE_SIGNATURE
    fi
  else
    gnome-shell --headless --wayland --no-x11 --wayland-display=wl-hd \
      --virtual-monitor 1280x800 >"$HOME/shell.log" 2>&1 &
    for _ in $(seq 1 50); do [ -S "$XDG_RUNTIME_DIR/wl-hd" ] && break; sleep 0.2; done
    export WAYLAND_DISPLAY=wl-hd GDK_BACKEND=wayland
    sleep 2
  fi
  python3 -I "$TOOLS/probe_app.py" >/dev/null 2>&1 &
  export PROBE_PID=$!
  sleep 2
  set +e
  "$@"
  status=$?
  kill $(jobs -p) 2>/dev/null
  sleep 1
  exit $status
' inner "$@"
