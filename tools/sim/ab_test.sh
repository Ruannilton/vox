#!/usr/bin/env bash
# A/B: frames_in_flight (2,3) x chunks_per_batch (16,8), N repeticoes.
# Uso: bash tools/ab_test.sh [reps]
set -u
REPS=${1:-3}
cd "$(cd "$(dirname "$0")/.." && pwd)/bin"

case "$(uname -s)" in
  MINGW*|MSYS*|CYGWIN*)
    EXE_SUFFIX=".exe"
    IS_WINDOWS=1
    ;;
  *)
    EXE_SUFFIX=""
    IS_WINDOWS=0
    ;;
esac

kill_pid() {
  local pid=$1
  if [ "$IS_WINDOWS" -eq 1 ]; then
    taskkill //F //PID "$pid" >/dev/null 2>&1
  else
    kill -9 "$pid" >/dev/null 2>&1
  fi
}

list_port_pids() {
  if [ "$IS_WINDOWS" -eq 1 ]; then
    netstat -ano | grep ':8086' | grep LISTENING | awk '{print $NF}' | sort -u
  elif command -v lsof >/dev/null 2>&1; then
    lsof -ti tcp:8086 -sTCP:LISTEN 2>/dev/null | sort -u
  fi
}

port_listening() {
  if [ "$IS_WINDOWS" -eq 1 ]; then
    netstat -ano | grep ':8086' | grep -q LISTENING
  elif command -v lsof >/dev/null 2>&1; then
    lsof -ti tcp:8086 -sTCP:LISTEN >/dev/null 2>&1
  else
    ss -tln 2>/dev/null | grep -q ':8086'
  fi
}

run_case() {
  local frames=$1 batch=$2 rep=$3 tag="f${1}_b${2}_r${rep}"
  cat > "ab_${tag}.ini" <<EOF
[streaming]
vision=8
generation=23
unload=24
simulation=5
[compute]
chunks_per_batch=${batch}
batches_in_flight=3
[sync]
frames_in_flight=${frames}
EOF
  for pid in $(list_port_pids); do
    kill_pid "$pid"
    sleep 1
  done
  "./vox_tracy${EXE_SUFFIX}" --config "ab_${tag}.ini" --replay ../docs/examples/vs23_genstutter.jsonl > "ab_${tag}.log" 2>&1 &
  local app_pid=$!
  for i in $(seq 1 20); do
    if port_listening; then break; fi
    sleep 1
  done
  sleep 1
  "../tools/tracy/tracy-capture${EXE_SUFFIX}" -o "debug/0.1.35/tracy/AB_${tag}.tracy" -s 30 > "ab_${tag}_cap.log" 2>&1
  echo "case ${tag}: $(grep -E 'Frames' ab_${tag}_cap.log | tr -d '\n')"
  kill_pid "$app_pid"
  sleep 2
}

for rep in $(seq 1 "$REPS"); do
  run_case 2 16 "$rep"
  run_case 3 16 "$rep"
  run_case 2 8 "$rep"
  run_case 3 8 "$rep"
done
echo "AB_DONE"
