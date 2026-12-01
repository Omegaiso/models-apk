#!/bin/sh
# Envía tres trabajos de 3 s y comprueba que la cola no los solapa.
set -eu

MACBUILD="${MACBUILD:-$HOME/.local/bin/macbuild}"
if [ ! -x "$MACBUILD" ]; then
  echo "macbuild no está instalado en $MACBUILD" >&2
  exit 1
fi

submit() {
  name="$1"
  "$MACBUILD" submit "$name" --instance smoke --json -- \
    sh -lc 'date +%s; sleep 3; date +%s' |
    python3 -c 'import json,sys; print(json.load(sys.stdin)["id"])'
}

echo "Enviando tres trabajos..."
ID1=$(submit smoke-a)
ID2=$(submit smoke-b)
ID3=$(submit smoke-c)
echo "IDs: $ID1 $ID2 $ID3"

"$MACBUILD" wait "$ID1" >/dev/null
"$MACBUILD" wait "$ID2" >/dev/null
"$MACBUILD" wait "$ID3" >/dev/null

python3 - "$MACBUILD" "$ID1" "$ID2" "$ID3" <<'PY'
import subprocess
import sys

macbuild, *ids = sys.argv[1:]
intervals = []
for job_id in ids:
    out = subprocess.run(
        [macbuild, "logs", job_id], capture_output=True, text=True, check=True
    ).stdout
    values = [int(line) for line in out.splitlines() if line.strip().isdigit()]
    if len(values) < 2:
        print(f"FAIL: log incompleto para {job_id}: {out!r}")
        raise SystemExit(1)
    intervals.append((values[0], values[-1], job_id))

intervals.sort()
print("Intervalos:")
for start, end, job_id in intervals:
    print(f"  {job_id}: {start} → {end}")

for previous, current in zip(intervals, intervals[1:]):
    if current[0] < previous[1]:
        print(
            "FAIL: solapamiento entre {} y {}".format(previous[2], current[2]),
            file=sys.stderr,
        )
        raise SystemExit(1)
print("PASS: la cola ejecutó los tres trabajos en serie.")
PY
