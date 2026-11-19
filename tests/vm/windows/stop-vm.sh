#!/usr/bin/env bash
# Stop the test VM with an ACPI power button press and wait for QEMU to exit.
#
# ACPI shutdown rather than the monitor's `quit`: the guest flushes NTFS and
# shuts down normally, which matters because the overlay is reused across runs.
# (`shutdown /s` over SSH does not work: Windows strips the shutdown privilege
# from a network logon, so a standard user gets "Access is denied".)
set -euo pipefail

VM="${VM:-$HOME/VMs/morph-windows}"
MON="$VM/monitor.sock"
PIDFILE="$VM/qemu.pid"

if [[ ! -f $PIDFILE ]] || ! kill -0 "$(cat "$PIDFILE")" 2>/dev/null; then
  echo "VM not running"
  rm -f "$PIDFILE"
  exit 0
fi

[[ -S $MON ]] || { echo "monitor socket missing: $MON" >&2; exit 1; }

printf 'system_powerdown\n' | timeout 10 nc -N -U "$MON" -w 2 >/dev/null 2>&1 || true

for _ in $(seq 1 40); do
  if ! kill -0 "$(cat "$PIDFILE")" 2>/dev/null; then
    rm -f "$PIDFILE" "$MON"
    echo "VM stopped"
    exit 0
  fi
  sleep 3
done

echo "guest did not power off within 120s; QEMU still running (pid $(cat "$PIDFILE"))" >&2
exit 1
