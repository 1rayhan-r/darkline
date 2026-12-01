#!/bin/bash
# m4-run.sh COMMAND ARGS...: run a build or test on a machine that also takes timings (macbook-m4),
# yielding to them. It waits while /tmp/reader-bench.lock names a live process (a measurement
# holds it; a dead holder's lock is free), and registers itself in /tmp/reader-builds/ while it
# runs, so a measurement that takes the lock waits for it to finish. Builds share sccache and one
# warm target directory per branch family: ~/build/target-$M4_FAMILY (default main).
#   scripts/m4-run.sh cargo test --workspace --release
set -u
export PATH=$HOME/.cargo/bin:$PATH
LOCK=/tmp/reader-bench.lock
REG=/tmp/reader-builds
holder() {
    local p
    p=$(sed -n 's/.*"pid": *\([0-9][0-9]*\).*/\1/p' "$LOCK" 2>/dev/null | head -1)
    [ -n "$p" ] && kill -0 "$p" 2>/dev/null && echo "$p"
}
mkdir -p "$REG" && chmod 1777 "$REG" 2>/dev/null
# Before anything holds a lock: a server started under one inherits its descriptor and keeps it.
sccache --start-server > /dev/null 2>&1
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$HOME/build/target-${M4_FAMILY:-main}}
said=
while :; do
    while p=$(holder); do
        [ -n "$said" ] || echo "m4-run: waiting for the timing run holding $LOCK (pid $p): $(cat "$LOCK")" >&2
        said=1
        sleep 10
    done
    printf '{"pid": %s, "started": "%s", "dir": "%s", "cmd": "%s"}\n' $$ "$(date +%Y-%m-%dT%H:%M:%S)" "$PWD" "${*//\"/\'}" > "$REG/$$"
    holder > /dev/null || break
    # A measurement took the lock in between: it goes first.
    rm -f "$REG/$$"
done
trap 'rm -f "$REG/$$"' EXIT
trap 'exit 130' INT TERM
"$@"
