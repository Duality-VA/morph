#!/usr/bin/env bash
# Boot the test VM headless, on a throwaway overlay of the golden image.
#
# -display none + monitor socket + SSH on localhost:2222. Nothing here needs a
# GUI: the guest is driven entirely over SSH. boot-provision.sh is the one with
# a display, used only for the initial install/provisioning.
#
# The overlay is what makes runs disposable: qcow2 reads the golden image for
# anything unmodified and records writes in the overlay. Delete the overlay and
# the next boot is byte-identical to the golden state.
set -euo pipefail

VM="${VM:-$HOME/VMs/morph-windows}"
PORT="${PORT:-2222}"
GOLDEN="$VM/base.qcow2"
OVERLAY="$VM/run.qcow2"

[[ -f $GOLDEN ]] || { echo "missing golden image: $GOLDEN" >&2; exit 1; }

if [[ ! -f $OVERLAY ]]; then
  echo "creating overlay from $(basename "$GOLDEN")"
  qemu-img create -q -f qcow2 -b "$GOLDEN" -F qcow2 "$OVERLAY"
fi

# swtpm exits when its QEMU client goes away, so each boot owns this step.
if [[ ! -S $VM/tpm/swtpm-sock ]]; then
  mkdir -p "$VM/tpm"
  swtpm socket --tpm2 --daemon \
    --tpmstate dir="$VM/tpm" \
    --ctrl type=unixio,path="$VM/tpm/swtpm-sock"
fi

mkdir -p "$VM/logs"
LOG="$VM/logs/qemu-$(date +%Y%m%d-%H%M%S).log"

# setsid + nohup: a plain `&` makes QEMU a child of the launching shell, so it
# dies of SIGHUP the moment that shell exits. Detaching from the session and
# nulling stdin is what makes the VM outlive the script that started it.
# The pid file is the exact handle for stopping; pattern matching on command
# lines is unreliable (any shell that merely mentions the overlay matches).
#
# hostfwd is bound to 127.0.0.1 explicitly: with an empty host address QEMU
# listens on every interface, which would expose an SSH service (with password
# auth enabled) to the local network. Keep comments outside the continued
# command — a '#' line inside it splices into the command and swallows the rest.
setsid nohup qemu-system-x86_64 \
  -accel kvm \
  -machine q35 \
  -cpu host \
  -smp 4 \
  -m 8192 \
  -drive if=pflash,format=raw,readonly=on,file=/usr/share/edk2/x64/OVMF_CODE.4m.fd \
  -drive if=pflash,format=raw,file="$VM/OVMF_VARS.fd" \
  -device ahci,id=sata0 \
  -drive id=disk0,if=none,format=qcow2,file="$OVERLAY" \
  -device ide-hd,drive=disk0,bus=sata0.0 \
  -chardev socket,id=chrtpm,path="$VM/tpm/swtpm-sock" \
  -tpmdev emulator,id=tpm0,chardev=chrtpm \
  -device tpm-tis,tpmdev=tpm0 \
  -nic "user,model=e1000e,hostfwd=tcp:127.0.0.1:${PORT}-:22" \
  -display none \
  -monitor "unix:$VM/monitor.sock,server,nowait" \
  </dev/null >>"$LOG" 2>&1 &
pid=$!
echo "$pid" >"$VM/qemu.pid"
sleep 1
kill -0 "$pid" 2>/dev/null || { echo "qemu died on startup; see $LOG" >&2; exit 1; }
echo "qemu pid $pid - log $LOG"
