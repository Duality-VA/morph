#!/usr/bin/env bash
# Compatibility wrapper. The harness moved to vm.sh, which has subcommands,
# a status view and a formatted summary. This stays so older notes and
# scripts that call run-tests.sh keep working.
#
#   ./run-tests.sh                  ->  ./vm.sh test
#   ./run-tests.sh --fresh          ->  ./vm.sh test --fresh
#   ./run-tests.sh -p engine-core   ->  ./vm.sh test -p engine-core
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
exec "$here/vm.sh" test "$@"
