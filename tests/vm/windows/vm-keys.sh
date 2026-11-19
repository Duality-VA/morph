#!/usr/bin/env bash
# Type into the Windows VM over the QEMU human monitor (sendkey).
#
# The guest needs no tools for this: sendkey injects keystrokes at the
# virtual-keyboard level, which works even on the UAC secure desktop.
# Requires the VM to be running via boot-provision.sh (which exposes the
# monitor socket) — this script cannot see the screen, so a human must
# watch the guest and say which subcommand to fire and when.
#
# Usage:
#   vm-keys.sh login       type the setup password + Enter (login screen,
#                          with `setup` selected as the last-logged-on user)
#   vm-keys.sh provision   open elevated PowerShell and launch the seed CD's
#                          provision.ps1 (run at the desktop, as setup)
#   vm-keys.sh text "..."  type an arbitrary string (no Enter)
#   vm-keys.sh keys "..."  send raw sendkey combos, e.g. "ctrl-esc ret"
set -euo pipefail

VM="${VM:-$HOME/VMs/morph-windows}"
MON="$VM/monitor.sock"

[[ -S $MON ]] || { echo "monitor socket missing: $MON (boot the VM with boot-provision.sh)" >&2; exit 1; }

# --- one key name per character -----------------------------------------------
# QEMU sendkey names: letters/digits are literal; symbols map to key names,
# uppercase and shifted symbols get a shift- prefix.
qkey() {
  local c=$1
  case $c in
    [a-z0-9]) printf '%s' "$c" ;;
    [A-Z])    printf 'shift-%s' "$(tr '[:upper:]' '[:lower:]' <<<"$c")" ;;
    ' ')      printf 'spc' ;;
    '-')      printf 'minus' ;;
    '_')      printf 'shift-minus' ;;
    '=')      printf 'equal' ;;
    '+')      printf 'shift-equal' ;;
    '[')      printf 'bracket_left' ;;
    '{')      printf 'shift-bracket_left' ;;
    ']')      printf 'bracket_right' ;;
    '}')      printf 'shift-bracket_right' ;;
    ';')      printf 'semicolon' ;;
    ':')      printf 'shift-semicolon' ;;
    "'")      printf 'apostrophe' ;;
    '"')      printf 'shift-apostrophe' ;;
    ',')      printf 'comma' ;;
    '.')      printf 'dot' ;;
    '/')      printf 'slash' ;;
    '\')      printf 'backslash' ;;
    '|')      printf 'shift-backslash' ;;
    '`')      printf 'grave' ;;
    '~')      printf 'shift-grave' ;;
    '!')      printf 'shift-1' ;;
    '@')      printf 'shift-2' ;;
    '#')      printf 'shift-3' ;;
    '$')      printf 'shift-4' ;;
    '%')      printf 'shift-5' ;;
    '^')      printf 'shift-6' ;;
    '&')      printf 'shift-7' ;;
    '*')      printf 'shift-8' ;;
    '(')      printf 'shift-9' ;;
    ')')      printf 'shift-0' ;;
    *)        echo "unmapped character: $c" >&2; return 1 ;;
  esac
}

# --- transport -----------------------------------------------------------------
# -N closes the socket once stdin is done (without it nc hangs forever waiting
# for the monitor to hang up, which is what wedged the first attempt), -w bounds
# the final read, and output is discarded: the monitor echoes every character it
# receives, which is noise here. A hard `timeout` is the last resort.
monitor() { timeout 15 nc -N -U "$MON" -w 2 >/dev/null 2>&1; }

# Per-key pause: the guest's typematic handling merges keys sent faster than
# this, which can produce a stuck modifier or a dropped character.
type_text() {
  local s=$1 i
  {
    for (( i=0; i<${#s}; i++ )); do
      printf 'sendkey %s\n' "$(qkey "${s:i:1}")"
      sleep 0.05
    done
  } | monitor
}

send_keys() {   # space-separated raw combos, e.g. "ctrl-esc ret"
  local combo
  {
    for combo in $1; do
      printf 'sendkey %s\n' "$combo"
      sleep 0.2
    done
  } | monitor
}

# --- subcommands -----------------------------------------------------------------
case ${1:-} in
  login)
    type_text 'morph-setup-1'
    sleep 1
    send_keys 'ret'
    ;;
  shell)
    # Open Start, search for PowerShell, launch ELEVATED (ctrl-shift-ret),
    # then answer the UAC prompt with alt-y. Works on the secure desktop
    # because sendkey injects scancodes below the OS UI layer.
    send_keys 'ctrl-esc'
    sleep 3
    type_text 'powershell'
    sleep 2
    send_keys 'ctrl-shift-ret'
    sleep 10
    send_keys 'alt-y'
    sleep 10
    ;;
  provision)
    # Assumes an elevated PowerShell console already has focus (see `shell`).
    # Finds the seed CD by scanning every filesystem drive for provision.ps1
    # (its drive letter varies between boots) and runs it.
    type_text "\$p = Get-PSDrive -PSProvider FileSystem | Where-Object { Test-Path (Join-Path \$_.Root 'provision.ps1') } | Select-Object -First 1; if (\$p) { & (Join-Path \$p.Root 'provision.ps1') }"
    sleep 1
    send_keys 'ret'
    ;;
  text) type_text "$2" ;;
  keys) send_keys "$2" ;;
  submit) send_keys 'ret' ;;
  raw) printf '%s\n' "$2" | timeout 15 nc -N -U "$MON" -w 2 ;;
  *) echo "usage: vm-keys.sh {login|shell|provision|text <s>|keys <combos>|submit|raw <cmd>}" >&2; exit 1 ;;
esac
