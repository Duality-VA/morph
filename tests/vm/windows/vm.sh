#!/usr/bin/env bash
# One entry point for the Windows test VM.
#
#   ./vm.sh status                 where things stand, in one screen
#   ./vm.sh test [-p CRATE]        run the suite (boots the VM on demand)
#   ./vm.sh test --fresh           discard the overlay first (clean machine)
#   ./vm.sh test --verbose -p x    stream the build instead of summarising
#   ./vm.sh up | down | reset      machine lifecycle
#   ./vm.sh logs [n] | show [log]  find and read past runs
#   ./vm.sh ssh [cmd...]           a shell (or one command) in the guest
#   ./vm.sh doctor                 check host prerequisites
#
# Design notes:
# - The golden image (base.qcow2) is never booted directly; every run uses a
#   throwaway qcow2 overlay on top of it, so "reset" is just deleting a file.
# - The overlay is reused between runs so target/ stays warm. --fresh is the
#   escape hatch when you need a machine that has never run these tests.
# - Output is line-oriented and colourised only on a TTY, so the same script
#   works in a pipe, in make, and in CI without special cases.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
VM="${VM:-$HOME/VMs/morph-windows}"
PORT="${PORT:-2222}"
KEY="${KEY:-$HOME/.ssh/morph-win-vm}"
REPO="$(cd "$HERE/../../.." && pwd)"
GOLDEN="$VM/base.qcow2"
OVERLAY="$VM/run.qcow2"
PIDFILE="$VM/qemu.pid"
MONITOR="$VM/monitor.sock"
LOGDIR="$VM/logs"
SSH_OPTS=(-i "$KEY" -o IdentitiesOnly=yes -o StrictHostKeyChecking=no
          -o UserKnownHostsFile=/dev/null -o ConnectTimeout=8 -p "$PORT")

if [[ -t 1 && -z ${NO_COLOR:-} ]]; then
  ok=$'\e[32m'; bad=$'\e[31m'; warn=$'\e[33m'; dim=$'\e[2m'; bold=$'\e[1m'; off=$'\e[0m'
else
  ok=; bad=; warn=; dim=; bold=; off=
fi

die()  { printf '%s\n' "${bad}error${off} $*" >&2; exit 1; }
step() { printf '  %-10s %s\n' "$1" "$2"; }

# This harness runs Windows tests FROM a Linux host. On Windows itself the
# ordinary `cargo test --workspace` is the real thing, so say that plainly
# instead of failing later on missing KVM or a missing image. Covers Git Bash /
# MSYS2 / Cygwin; WSL reports Linux and is handled by the doctor checks.
case "$(uname -s)" in
  MINGW*|MSYS*|CYGWIN*|Windows_NT)
    die "this harness is for running Windows tests from Linux.
       On Windows, skip it and run: cargo test --workspace"
    ;;
  Darwin)
    die "macOS has no KVM, so this harness cannot run here.
       Windows verification needs a real Windows machine or CI."
    ;;
esac

# ---------------------------------------------------------------------------
# machine helpers
# ---------------------------------------------------------------------------

qemu_pid() { [[ -f $PIDFILE ]] && cat "$PIDFILE"; }

is_running() {
  local pid; pid=$(qemu_pid) || return 1
  [[ -n $pid ]] && kill -0 "$pid" 2>/dev/null
}

ssh_ready() {
  local banner
  banner=$(timeout 5 bash -c "exec 3<>/dev/tcp/127.0.0.1/$PORT; head -c 4 <&3" 2>/dev/null || true)
  [[ $banner == SSH- ]]
}

wait_for_ssh() {
  local deadline=$((SECONDS + ${1:-300}))
  while (( SECONDS < deadline )); do
    ssh_ready && return 0
    is_running || return 1
    sleep 2
  done
  return 1
}

remote() { ssh "${SSH_OPTS[@]}" dev@127.0.0.1 "$@"; }

# PowerShell with cargo on PATH. The PATH entry has to be set inside the guest:
# sshd's environment predates the rustup install, so cargo is not inherited.
remote_ps() {
  # shellcheck disable=SC2016  # $env: / $u are PowerShell, expanded guest-side
  remote "powershell -NoProfile -Command \"\$env:PATH = \\\"\$env:USERPROFILE\\.cargo\\bin;\$env:PATH\\\"; \$env:CARGO_TERM_COLOR='never'; $1\""
}

# Run cargo through cmd.exe, not PowerShell. PowerShell turns every stderr
# line of a native command into an error record ('cargo : ...', 'At line:1
# char:124', 'CategoryInfo ...'), which pollutes the log and reorders it
# relative to stdout. cmd.exe passes both streams through untouched, and it is
# the guest's default SSH shell, so no wrapper is needed at all.
remote_cargo() {
  remote "cd /d %USERPROFILE%\work\morph && set \"PATH=%USERPROFILE%\.cargo\bin;%PATH%\" && set \"CARGO_TERM_COLOR=never\" && set \"MORPH_WINDOWS_TRASH_TESTS=1\" && cargo test $1 2>&1"
}

img_size() {  # -U: read sizes even while the VM holds the image locked
  # 'disk size: 1 GiB' — no parentheses (those are on 'virtual size')
  qemu-img info -U "$1" 2>/dev/null | awk '/^disk size:/ {sub(/^disk size: */, ""); print; exit}'
}

age_of() {
  local secs=$(( $(date +%s) - $(stat -c %Y "$1") ))
  if   (( secs < 3600 ));  then printf '%dm' $(( secs / 60 ))
  elif (( secs < 86400 )); then printf '%dh' $(( secs / 3600 ))
  else                          printf '%dd' $(( secs / 86400 )); fi
}

# ---------------------------------------------------------------------------
# log summary
# ---------------------------------------------------------------------------

# Parse a cargo test log into records:
#   R|target|status|passed|failed|ignored|duration
#   F|target|test name
parse_log() {
  awk '
    # A result line can arrive BEFORE its target line: cargo writes the
    # "Running ..." banner to stderr (unbuffered) while the test binary writes
    # its summary to stdout (block-buffered through a pipe). Buffer results
    # that have no target yet and attach them to the next target seen.
    /^[[:space:]]+Running / {
      line = $0; sub(/^[[:space:]]+Running /, "", line)
      sub(/ \(.*\)$/, "", line)
      n = split(line, parts, /[\\\/]/)
      target = parts[n]; sub(/[[:space:]]+$/, "", target); sub(/\.rs$/, "", target)
      cur = target
      for (j = 1; j <= npend; j++) print pending[j]
      npend = 0
      next
    }
    /^[[:space:]]+Doc-tests / {
      line = $0; sub(/^[[:space:]]+Doc-tests /, "", line)
      cur = "doc:" line
      for (j = 1; j <= npend; j++) print pending[j]
      npend = 0
      next
    }
    /^[(]/ { next }
    /^test result: / {
      status = $3; sub(/\.$/, "", status)
      rec = sprintf("R|%s|%s|%s|%s|%s|%s", cur, status, $4, $6, $8, $NF)
      if (cur == "") pending[++npend] = rec; else print rec
      next
    }
    /^failures:$/ { infail = 1; next }
    infail && /^[[:space:]]{4}[^[:space:]]/ {
      name = $0; sub(/^[[:space:]]+/, "", name)
      if (cur != "") print "F|" cur "|" name
      next
    }
    infail && /^[[:space:]]*$/ { infail = 0 }
    END { for (j = 1; j <= npend; j++) print pending[j] }
  ' "$1"
}

# Pretty summary of one log. Returns 0 when everything passed.
summarize_log() {
  local log=$1 records total_p=0 total_f=0 total_i=0 any_fail=0 target
  records=$(parse_log "$log")

  if ! grep -q '^R|' <<<"$records"; then
    printf '  %sbuild failed before any test ran%s\n' "$warn" "$off"
    grep -E "^(error\[|error:)" "$log" | head -5 | sed 's/^/    /' || true
    return 1
  fi

  local -A p f dur st
  local -a order=()
  # R records carry six fields after the kind: target, status, passed,
  # failed, ignored, duration. Reading them into six named vars avoids the
  # trap of the last var swallowing 'ignored|duration'.
  while IFS='|' read -r kind t a b c d e; do
    case $kind in
      R)
        [[ -n ${p[$t]+x} ]] || order+=("$t")
        st[$t]=$a; p[$t]=$b; f[$t]=$c
        dur[$t]=$e
        total_p=$(( total_p + b )); total_f=$(( total_f + c )); total_i=$(( total_i + d ))
        [[ $a == FAILED ]] && any_fail=1
        ;;
    esac
  done <<<"$records"

  for target in "${order[@]}"; do
    local counts=$(( p[$target] + f[$target] ))
    if [[ ${st[$target]} == FAILED ]]; then
      printf '    %-20s %sFAIL%s  %s of %s failed\n' "$target" "$bad" "$off" "${f[$target]}" "$counts"
    else
      printf '    %-20s %sok%s    %s tests   %s\n' "$target" "$ok" "$off" "${p[$target]}" "${dur[$target]}"
    fi
    while IFS='|' read -r kind t name; do
      [[ $kind == F && $t == "$target" ]] && printf '      %s%s%s\n' "$dim" "$name" "$off"
    done <<<"$records"
  done

  printf '  %-10s ' "summary"
  if (( any_fail )); then
    printf '%s%s passed, %s failed%s' "$bad" "$total_p" "$total_f" "$off"
  else
    printf '%s%s passed%s' "$ok" "$total_p" "$off"
  fi
  (( total_i > 0 )) && printf ', %s ignored' "$total_i"
  printf '\n'
  (( any_fail == 0 ))
}

# ---------------------------------------------------------------------------
# commands
# ---------------------------------------------------------------------------

cmd_status() {
  printf '%sWindows test VM%s\n\n' "$bold" "$off"

  if [[ -f $GOLDEN ]]; then
    step "golden" "$(basename "$GOLDEN")  $(date -d "@$(stat -c %Y "$GOLDEN")" '+%Y-%m-%d %H:%M')  ($(img_size "$GOLDEN"))"
  else
    step "golden" "${bad}missing${off} — run the one-time setup (see README)"
  fi

  if [[ -f $OVERLAY ]]; then
    step "overlay" "$(basename "$OVERLAY")  $(age_of "$OVERLAY") old, $(img_size "$OVERLAY")"
  else
    step "overlay" "${dim}none — created on next boot (golden state)${off}"
  fi

  if is_running; then
    if ssh_ready; then
      step "machine" "qemu $(qemu_pid) running, ${ok}ssh ok${off} (:$PORT)"
    else
      step "machine" "qemu $(qemu_pid) running, ${warn}ssh not answering${off}"
    fi
  else
    step "machine" "${dim}stopped${off}"
  fi

  local last; last=$(ls -1t "$LOGDIR"/test-*.log 2>/dev/null | head -1 || true)
  if [[ -n $last ]]; then
    local rec counts
    rec=$(parse_log "$last")
    counts=$(awk -F'|' '/^R/{p+=$4; f+=$5} END{printf "%d passed, %d failed", p, f}' <<<"$rec")
    local when; when=$(date -d "@$(stat -c %Y "$last")" '+%Y-%m-%d %H:%M')
    if grep -q "|FAILED|" <<<"$rec"; then
      step "last run" "$when  ${bad}FAIL${off}  $counts  ${dim}$(basename "$last")${off}"
    else
      step "last run" "$when  ${ok}PASS${off}  $counts  ${dim}$(basename "$last")${off}"
    fi
  else
    step "last run" "${dim}none yet${off}"
  fi
  printf '\n'
}

cmd_up() {
  if ssh_ready; then
    step "machine" "${ok}already up${off} (ssh :$PORT)"
    return 0
  fi
  [[ -f $GOLDEN ]] || die "golden image missing: $GOLDEN"
  step "boot" "$(basename "$OVERLAY")$( [[ -f $OVERLAY ]] || printf ' (new overlay)')"
  "$HERE/boot-headless.sh" >/dev/null
  wait_for_ssh 300 || die "guest SSH never came up; see $LOGDIR/qemu-*.log"
  step "machine" "${ok}up${off} (ssh :$PORT)"
}

cmd_down() {
  "$HERE/stop-vm.sh"
}

cmd_reset() {
  is_running && die "stop the VM first: ./vm.sh down"
  rm -f "$OVERLAY" "$MONITOR" "$PIDFILE"
  step "reset" "overlay discarded — next boot is the golden state"
}

cmd_test() {
  local fresh=0 verbose=0
  local -a cargo_args=()
  while [[ $# -gt 0 ]]; do
    case $1 in
      --fresh)   fresh=1 ;;
      --verbose|-v) verbose=1 ;;
      --) shift; cargo_args+=("$@"); break ;;
      *) cargo_args+=("$1") ;;
    esac
    shift
  done
  [[ ${#cargo_args[@]} -gt 0 ]] || cargo_args=(--workspace)
  # Report every failure, not just the first: the point is a complete picture.
  [[ " ${cargo_args[*]} " == *" --no-fail-fast "* ]] || cargo_args+=(--no-fail-fast)

  (( fresh )) && { is_running && die "--fresh needs the VM stopped: ./vm.sh down"; rm -f "$OVERLAY"; }

  # --- boot
  if ssh_ready; then
    step "boot" "reused (already up)"
  else
    step "boot" "booting$( [[ -f $OVERLAY ]] || printf ' from golden image')"
    "$HERE/boot-headless.sh" >/dev/null
    wait_for_ssh 300 || die "guest SSH never came up; see $LOGDIR/qemu-*.log"
  fi

  # --- transfer
  local bundle; bundle=$(mktemp -t morph.XXXXXX.bundle)
  # shellcheck disable=SC2064
  trap "rm -f '$bundle'" RETURN
  local sha; sha=$(git -C "$REPO" rev-parse --short HEAD)
  git -C "$REPO" bundle create -q "$bundle" HEAD
  scp -q -i "$KEY" -o IdentitiesOnly=yes -o StrictHostKeyChecking=no \
      -o UserKnownHostsFile=/dev/null -P "$PORT" "$bundle" dev@127.0.0.1: \
    || die "could not copy the bundle into the guest"
  # shellcheck disable=SC2016
  remote_ps '$u=$env:USERPROFILE; $b=(Get-ChildItem $u -Filter "morph.*.bundle" | Sort-Object LastWriteTime | Select-Object -Last 1).FullName; if (-not (Test-Path "$u\work\morph")) { New-Item -ItemType Directory -Force -Path "$u\work" | Out-Null; git clone -q $b "$u\work\morph" }; cd "$u\work\morph"; git fetch -q $b HEAD; git checkout -q -f FETCH_HEAD; git rev-parse --short HEAD' \
    >/dev/null 2>&1 || die "could not sync the repo in the guest"
  step "transfer" "$sha -> guest  $(du -h "$bundle" | cut -f1)"

  # --- run
  mkdir -p "$LOGDIR"
  local log; log="$LOGDIR/test-$(date +%Y%m%d-%H%M%S).log"
  step "command" "cargo test ${cargo_args[*]}"

  if (( verbose )); then
    remote_cargo "${cargo_args[*]}" 2>&1 | tee "$log" | grep -E "^(test result:|error)" || true
  else
    remote_cargo "${cargo_args[*]}" >"$log" 2>&1 || true
  fi

  printf '\n  %-10s\n' "results"
  local rc=0
  summarize_log "$log" || rc=1
  printf '\n  %-10s %s\n\n' "log" "$log"
  return $rc
}

cmd_logs() {
  local n=${1:-5}
  ls -1t "$LOGDIR"/test-*.log 2>/dev/null | head -"$n" | while read -r log; do
    local rec counts tag
    rec=$(parse_log "$log")
    counts=$(awk -F'|' '/^R/{p+=$4; f+=$5} END{printf "%4d passed %3d failed", p, f}' <<<"$rec")
    if grep -q "|FAILED|" <<<"$rec"; then tag="${bad}FAIL${off}"; else tag="${ok}PASS${off}"; fi
    printf '  %s  %s  %s  %s\n' "$(date -d "@$(stat -c %Y "$log")" '+%Y-%m-%d %H:%M')" "$tag" "$counts" "$(basename "$log")"
  done
}

cmd_show() {
  local log=${1:-}
  [[ -n $log ]] || log=$(ls -1t "$LOGDIR"/test-*.log 2>/dev/null | head -1)
  [[ -f $log ]] || die "no such log: ${log:-<none>}"
  summarize_log "$log" || true
  printf '\n  %-10s %s\n' "log" "$log"
}

cmd_ssh() {
  ssh_ready || die "VM not reachable on :$PORT — try ./vm.sh up"
  if [[ $# -gt 0 ]]; then
    remote "$@"
  else
    printf '%sguest shell (dev@morph-w11). Default shell is cmd.exe.%s\n' "$dim" "$off"
    remote
  fi
}

cmd_seed() { "$HERE/mkseed.sh"; }

cmd_keys() { "$HERE/vm-keys.sh" "$@"; }

cmd_doctor() {
  local failed=0
  check() {  # check <label> <test-command...>
    local label=$1; shift
    if "$@" >/dev/null 2>&1; then
      printf '  %s✓%s %s\n' "$ok" "$off" "$label"
    else
      printf '  %s✗%s %s\n' "$bad" "$off" "$label"; failed=1
    fi
  }

  check "/dev/kvm available"        test -r /dev/kvm
  check "qemu-system-x86_64"        command -v qemu-system-x86_64
  check "qemu-img"                  command -v qemu-img
  check "swtpm"                     command -v swtpm
  check "nc (unix sockets)"         command -v nc
  check "ssh/scp"                   command -v ssh
  check "xorriso (seed ISO)"        command -v xorriso
  check "UEFI firmware"             test -f /usr/share/edk2/x64/OVMF_CODE.4m.fd
  check "golden image"              test -f "$GOLDEN"
  check "UEFI vars"                 test -f "$VM/OVMF_VARS.fd"
  check "ssh key ($KEY)"            test -f "$KEY"
  check "windows ISO"               test -f "$VM/iso/win11.iso"
  check "seed ISO"                  test -f "$VM/iso/seed.iso"
  if qemu-img check -U "$GOLDEN" >/dev/null 2>&1; then
    printf '  %s✓%s golden image consistency\n' "$ok" "$off"
  else
    printf '  %s✗%s golden image consistency — run: qemu-img check %s\n' "$bad" "$off" "$GOLDEN"; failed=1
  fi

  local avail; avail=$(df -Pk "$VM" | awk 'NR==2{print int($4/1048576)}')
  if (( avail > 10 )); then
    printf '  %s✓%s free disk (%s GiB)\n' "$ok" "$off" "$avail"
  else
    printf '  %s✗%s free disk (%s GiB, need >10)\n' "$bad" "$off" "$avail"; failed=1
  fi

  if is_running; then
    printf '  %s·%s port :%s in use by the running VM\n' "$dim" "$off" "$PORT"
  elif timeout 2 bash -c "cat < /dev/null > /dev/tcp/127.0.0.1/$PORT" 2>/dev/null; then
    printf '  %s✗%s port :%s already in use by another process\n' "$bad" "$off" "$PORT"; failed=1
  else
    printf '  %s✓%s port :%s free\n' "$ok" "$off" "$PORT"
  fi

  printf '\n'
  if (( failed )); then printf '%sdoctor: problems found%s\n' "$bad" "$off"; return 1; fi
  printf '%sdoctor: all checks passed%s\n' "$ok" "$off"
}

usage() {
  cat <<'EOF'
Windows test VM — one entry point.

  ./vm.sh status              machine state, golden/overlay age, last run
  ./vm.sh test [opts] [args]  run the suite (boots the VM if needed)
      --fresh                 discard the overlay first (clean machine)
      --verbose, -v           stream the build instead of summarising
      -p CRATE                anything else is passed to cargo test
  ./vm.sh up | down | reset   start, stop, or discard the overlay
  ./vm.sh logs [n]            recent runs, newest first
  ./vm.sh show [log]          pretty summary of a run (default: latest)
  ./vm.sh ssh [cmd...]        guest shell, or run one command there
  ./vm.sh doctor              host prerequisites (kvm, qemu, swtpm, images)
  ./vm.sh seed                rebuild the seed ISO (unattend + provisioning)
  ./vm.sh keys <sub>          type into the GUI VM (see vm-keys.sh)

Environment: VM (default ~/VMs/morph-windows), PORT (2222), KEY (~/.ssh/morph-win-vm)

Examples:
  ./vm.sh test -p engine-fs-local --lib     fast loop while iterating
  ./vm.sh test                              full workspace before handing off
  ./vm.sh test --fresh                      reproduce on a pristine machine
EOF
}

main() {
  local cmd=${1:-status}; shift || true
  case $cmd in
    status)  cmd_status "$@" ;;
    up)      cmd_up "$@" ;;
    down)    cmd_down "$@" ;;
    reset)   cmd_reset "$@" ;;
    test)    cmd_test "$@" ;;
    logs)    cmd_logs "$@" ;;
    show)    cmd_show "$@" ;;
    ssh)     cmd_ssh "$@" ;;
    doctor)  cmd_doctor "$@" ;;
    seed)    cmd_seed "$@" ;;
    keys)    cmd_keys "$@" ;;
    help|-h|--help) usage ;;
    *) printf 'unknown command: %s\n\n' "$cmd" >&2; usage >&2; exit 2 ;;
  esac
}

main "$@"
