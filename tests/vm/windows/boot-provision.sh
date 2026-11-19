#!/usr/bin/env bash
# Boot the VM into the provisioned-for-testing state: disk boots, NIC up,
# seed ISO attached, SSH forwarded. Used for the one manual provisioning
# session; afterwards the VM is driven headless over SSH.
set -euo pipefail

VM="${VM:-$HOME/VMs/morph-windows}"

for f in \
  /usr/share/edk2/x64/OVMF_CODE.4m.fd \
  "$VM/OVMF_VARS.fd" \
  "$VM/base.qcow2" \
  "$VM/iso/seed.iso"
do
  [[ -f $f ]] || { echo "missing: $f" >&2; exit 1; }
done

# --- software TPM (must be up before QEMU starts) ---------------------------
# swtpm exits when the QEMU instance it serves shuts down, so every boot
# script owns this step. Idempotent: reuse a live instance if present.
if [[ ! -S $VM/tpm/swtpm-sock ]]; then
  mkdir -p "$VM/tpm"
  swtpm socket --tpm2 --daemon \
    --tpmstate dir="$VM/tpm" \
    --ctrl type=unixio,path="$VM/tpm/swtpm-sock"
fi

# -nic user : slirp user-mode NAT. The guest sees a normal network behind a
#             virtual router; no host firewall, bridge, or root setup.
#             hostfwd maps host port 2222 -> guest port 22, so once sshd is
#             up inside, the host reaches the VM at ssh -p 2222 dev@localhost.
# e1000e    : inbox Windows driver; no virtio driver injection needed.
# seed ISO  : stays attached so provision.ps1 and authorized_keys are reachable.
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
  -drive id=cd1,if=none,format=raw,media=cdrom,file="$VM/iso/seed.iso" \
  -device ide-cd,drive=cd1,bus=sata0.1 \
  -chardev socket,id=chrtpm,path="$VM/tpm/swtpm-sock" \
  -tpmdev emulator,id=tpm0,chardev=chrtpm \
  -device tpm-tis,tpmdev=tpm0 \
  -nic user,model=e1000e,hostfwd=tcp:127.0.0.1:2222-:22 \
  -display gtk \
  -monitor unix:"$VM/monitor.sock",server,nowait
