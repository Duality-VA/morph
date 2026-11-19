#!/usr/bin/env bash
# Boot the Windows test VM into the installer, with the seed ISO attached.
#
# One-time use: installs Windows 11 Pro unattended into $VM/base.qcow2 via
# the autounattend.xml on the seed ISO. Needs a display (-display gtk) for
# this one boot; every later boot is headless and driven over SSH.
set -euo pipefail

VM="${VM:-$HOME/VMs/morph-windows}"

# --- preflight ---------------------------------------------------------------
for f in \
  /usr/share/edk2/x64/OVMF_CODE.4m.fd \
  "$VM/OVMF_VARS.fd" \
  "$VM/base.qcow2" \
  "$VM/iso/win11.iso" \
  "$VM/iso/seed.iso"
do
  [[ -f $f ]] || { echo "missing: $f" >&2; exit 1; }
done

# --- software TPM (must be up before QEMU starts) ----------------------------
# Idempotent: reuse a live instance, start one only if the socket is gone.
if [[ ! -S $VM/tpm/swtpm-sock ]]; then
  mkdir -p "$VM/tpm"
  swtpm socket --tpm2 --daemon \
    --tpmstate dir="$VM/tpm" \
    --ctrl type=unixio,path="$VM/tpm/swtpm-sock"
fi

# --- boot --------------------------------------------------------------------
# -boot once=d  : boot the installer CD on this boot only; after the
#                 mid-install reboot the disk takes over.
# -nic none     : no network during install, so OOBE stays fully local
#                 and cannot demand a Microsoft account.
# SATA + inbox drivers everywhere: no virtio driver injection, no
# drive-letter roulette. The workload is CPU-bound rustc, not disk I/O.
exec qemu-system-x86_64 \
  -accel kvm \
  -machine q35 \
  -cpu host \
  -smp 4 \
  -m 8192 \
  -drive if=pflash,format=raw,readonly=on,file=/usr/share/edk2/x64/OVMF_CODE.4m.fd \
  -drive if=pflash,format=raw,file="$VM/OVMF_VARS.fd" \
  -device ahci,id=sata0 \
  -drive id=disk0,if=none,format=qcow2,file="$VM/base.qcow2" \
  -device ide-hd,drive=disk0,bus=sata0.0 \
  -drive id=cd0,if=none,format=raw,media=cdrom,file="$VM/iso/win11.iso" \
  -device ide-cd,drive=cd0,bus=sata0.1 \
  -drive id=cd1,if=none,format=raw,media=cdrom,file="$VM/iso/seed.iso" \
  -device ide-cd,drive=cd1,bus=sata0.2 \
  -chardev socket,id=chrtpm,path="$VM/tpm/swtpm-sock" \
  -tpmdev emulator,id=tpm0,chardev=chrtpm \
  -device tpm-tis,tpmdev=tpm0 \
  -boot once=d \
  -nic none \
  -display gtk
