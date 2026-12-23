#!/usr/bin/env bash
# Runs a command, and runs it once more if the compiler itself crashed (a segfault or an internal
# panic), which is a fault of the runner and not of the code. Cargo carries on from what it had built.
#   scripts/ci/cargo-retry.sh cargo test --locked ...
set -uo pipefail
log=$(mktemp)
crashed='rustc interrupted by SIG|the compiler unexpectedly panicked|\(signal: (4|7|9|11),'
"$@" 2>&1 | tee "$log"; status=${PIPESTATUS[0]}
if [ "$status" -ne 0 ] && grep -qE "$crashed" "$log"; then
  echo "::warning::The compiler crashed on this runner (not a fault in the code). Running once more."
  "$@" 2>&1 | tee "$log"; status=${PIPESTATUS[0]}
  if [ "$status" -ne 0 ] && grep -qE "$crashed" "$log"; then
    echo "::error::The compiler crashed twice on this runner. This is a runner fault: run the job again."
  fi
fi
rm -f "$log"
exit "$status"
