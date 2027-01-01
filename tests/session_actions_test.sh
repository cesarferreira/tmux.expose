#!/usr/bin/env bash
#
# Drives the real picker through renaming and killing sessions. Runs on a
# private tmux server, so it never touches the sessions of whoever runs it.

set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
binary="${TMUX_EXPOSE_BINARY:-${repo_root}/target/debug/tmux-expose}"
socket="tmux-expose-test-$$"

t() {
  env -u TMUX -u TMUX_PANE tmux -L "${socket}" -f /dev/null "$@"
}

# A second private server, for running the picker from outside tmux. TMUX_TMPDIR
# keeps its "default" socket away from the real one.
outside_dir="$(mktemp -d)"
outside() {
  env -u TMUX -u TMUX_PANE TMUX_TMPDIR="${outside_dir}" tmux -f /dev/null "$@"
}

cleanup() {
  t kill-server 2>/dev/null || true
  outside kill-server 2>/dev/null || true
  rm -rf "${outside_dir:?}"
}
trap cleanup EXIT

fail() {
  printf 'FAILED: %s\n\nScreen:\n' "$1" >&2
  t capture-pane -p -t "${pane}" >&2 || true
  exit 1
}

# Sends each argument as one key press.
press() {
  t send-keys -t "${pane}" "$@"
}

type_text() {
  t send-keys -t "${pane}" -l "$1"
}

wait_for_screen() {
  for _ in {1..100}; do
    if t capture-pane -p -t "${pane}" | grep -qF -- "$1"; then
      return
    fi
    sleep 0.05
  done
  fail "screen never showed: $1"
}

assert_sessions() {
  local actual
  actual="$(t list-sessions -F '#{session_name}' | sort | paste -sd'|' -)"
  [[ "${actual}" == "$1" ]] || fail "expected sessions $1, got ${actual}"
}

# "api" sorts first and runs plain shells; the picker runs in "picker".
t new-session -d -s api -x 120 -y 24 sh
t new-session -d -s blog -x 120 -y 24 sh
t new-session -d -s picker -x 120 -y 24 sh
pane="$(t list-panes -t '=picker:' -F '#{pane_id}')"
type_text "TMUX_EXPOSE_TOGGLE_KEY=e '${binary}' --vim --columns 1"
press Enter
wait_for_screen 'q/Esc to quit'
press k k

# Rename. "e" is the toggle key, and must type a letter rather than quit.
press r
wait_for_screen 'Rename api'
press C-u
type_text 'web server'
press Enter
wait_for_screen ' web server ═'
assert_sessions 'blog|picker|web server'

# A duplicate is refused and leaves the dialog open to correct. tmux formats
# in the corrected name stay literal.
press r
wait_for_screen 'Rename web server'
press C-u
type_text 'blog'
press Enter
wait_for_screen 'duplicate session: blog'
wait_for_screen 'Rename web server'
press C-u
type_text 'z#S'
press Enter
wait_for_screen ' z#S ═'
assert_sessions 'blog|picker|z#S'

# Kill, after first declining.
press x
wait_for_screen 'Kill session?'
press n
wait_for_screen ' z#S ═'
assert_sessions 'blog|picker|z#S'
press x
wait_for_screen 'Kill session?'
press y
wait_for_screen ' picker ═'
assert_sessions 'blog|picker'

# The current session stays protected after being renamed.
press r
wait_for_screen 'Rename picker'
press C-u
type_text 'home'
press Enter
wait_for_screen ' home ═'
press x
wait_for_screen "Can't kill the current session"

# So does the only session left, once the picker has noticed it's alone.
t kill-session -t '=blog'
sleep 1
press x
wait_for_screen "Can't kill the only session"
assert_sessions 'home'

# Quit and wait for the picker to exit cleanly.
press q
type_text 'echo exit=$?'
press Enter
wait_for_screen 'exit=0'

# Outside tmux, the other session can vanish after the last refresh. A refresh
# interval this long guarantees the picker's own list is stale.
outside new-session -d -s one sh
outside new-session -d -s two sh
current="$(outside display-message -p '#S')"
target="$([[ "${current}" == one ]] && echo two || echo one)"
type_text "clear; env -u TMUX -u TMUX_PANE TMUX_TMPDIR='${outside_dir}' '${binary}' --columns 1 --refresh-interval 600000"
press Enter
wait_for_screen 'type to filter'
type_text "${target}"
wait_for_screen "Search: ${target}"
press C-x
wait_for_screen "${target} · 1 window"
outside kill-session -t "=${current}"
press y
wait_for_screen "Can't kill the only session"
[[ "$(outside list-sessions -F '#{session_name}')" == "${target}" ]] || fail "killed the last session"
press C-c
printf 'session actions: ok\n'
