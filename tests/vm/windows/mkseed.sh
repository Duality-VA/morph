#!/usr/bin/env bash
# Build the seed ISO for the Windows test VM.
#
# Windows Setup implicitly scans every attached drive (CD-ROMs included) for a
# file named autounattend.xml at its root. This script packs the answer file,
# seed/provision.ps1 and the developer's public SSH key into one small ISO that
# is attached as a second CD-ROM during the install; provision.ps1 later finds
# itself the same way.
#
# No key material is committed. The public key is taken from the machine running
# this script, so a fresh provision trusts a key whose private half the operator
# actually holds. Override with KEY_PUB=/path/to/key.pub.
#
# Re-run after editing autounattend.xml or provision.ps1.
set -euo pipefail

VM="${VM:-$HOME/VMs/morph-windows}"
HERE="$(cd "$(dirname "$0")" && pwd)"

# Locate the public key to authorise for the guest `dev` account. The default
# key for this harness is ~/.ssh/morph-win-vm.pub; fall back to the usual
# personal keys so a new machine works without extra setup.
KEY_PUB="${KEY_PUB:-}"
if [[ -z $KEY_PUB ]]; then
  for candidate in "$HOME/.ssh/morph-win-vm.pub" \
                   "$HOME/.ssh/id_ed25519.pub" \
                   "$HOME/.ssh/id_rsa.pub"; do
    [[ -f $candidate ]] && { KEY_PUB=$candidate; break; }
  done
fi
[[ -n $KEY_PUB && -f $KEY_PUB ]] || {
  echo "no public key found (looked for ~/.ssh/{morph-win-vm,id_ed25519,id_rsa}.pub)" >&2
  echo "set KEY_PUB=/path/to/key.pub and re-run" >&2
  exit 1
}

# Stage the seed contents at the ISO root.
STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
cp "$HERE/unattend/autounattend.xml" "$STAGE/autounattend.xml"
cp "$HERE"/seed/* "$STAGE/"
cp "$KEY_PUB" "$STAGE/authorized_keys"

mkdir -p "$VM/iso"
xorriso -as mkisofs -quiet -V MORPH_SEED -J -joliet-long -r \
  -o "$VM/iso/seed.iso" "$STAGE"

echo "built: $VM/iso/seed.iso (authorised key: $KEY_PUB)"
