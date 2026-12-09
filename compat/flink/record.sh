#!/usr/bin/env bash
# Runs every case in compat/cases/ on Apache Flink and writes its
# expected.txt. See compat/cases/README.md.
#
# It starts the session cluster of compat/flink/compose.yaml, runs each
# job.sql with the SQL client, checks that the case ran exactly one job and
# that the job finished, and copies the rows that the print sink wrote to the
# TaskManager's standard output. It stops the cluster when it ends.
#
# Needs Docker with Compose, curl and jq. Port 8081 must be free.
set -euo pipefail

here=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
cases=$(cd -- "$here/../cases" && pwd)
compose=(docker compose --file "$here/compose.yaml" --profile client)
rest=http://127.0.0.1:8081

fail() {
  echo "error: $*" >&2
  exit 1
}

image=$("${compose[@]}" config --images | sort -u)
if [[ $(wc -l <<< "$image") -ne 1 || $image != *@sha256:* ]]; then
  fail "compose.yaml must use one image, pinned by digest, found: $image"
fi

work=$(mktemp -d)
cleanup() {
  "${compose[@]}" down --volumes --remove-orphans > /dev/null 2>&1 || true
  rm -rf -- "$work"
}
trap cleanup EXIT

"${compose[@]}" up --detach --quiet-pull jobmanager taskmanager

# Wait up to two minutes for the TaskManager to register.
for _ in $(seq 120); do
  registered=$(curl -sf "$rest/taskmanagers" | jq '.taskmanagers | length' 2> /dev/null || true)
  [[ $registered == 1 ]] && break
  sleep 1
done
if [[ $registered != 1 ]]; then
  "${compose[@]}" logs
  fail "the TaskManager did not register with the JobManager"
fi

version=$(curl -sf "$rest/config" | jq -r '."flink-version"')
[[ -n $version && $version != null ]] || fail "could not read the Flink version"
echo "Apache Flink $version, image $image"

list_jobs() {
  curl -sf "$rest/jobs/overview" | jq -c '[.jobs[] | {jid, state}]'
}

shopt -s nullglob
dirs=("$cases"/*/)
((${#dirs[@]} > 0)) || fail "no cases in $cases"

for dir in "${dirs[@]}"; do
  name=$(basename -- "$dir")
  [[ -f $dir/job.sql ]] || fail "$name has no job.sql"
  echo "case $name"

  before=$(list_jobs)
  lines=$("${compose[@]}" logs --no-log-prefix taskmanager | wc -l)

  if ! "${compose[@]}" run --rm -T sql-client bin/sql-client.sh \
    -i /opt/racewater/init.sql -f "/cases/$name/job.sql" > "$work/$name.log" 2>&1; then
    cat "$work/$name.log"
    fail "$name failed in the SQL client"
  fi

  # The jobs this case started: exactly one, and it must have finished.
  new=$(jq -c --argjson before "$before" \
    '[.[] | select(.jid as $j | $before | map(.jid) | index($j) | not)]' <<< "$(list_jobs)")
  if [[ $(jq length <<< "$new") != 1 || $(jq -r '.[0].state' <<< "$new") != FINISHED ]]; then
    cat "$work/$name.log"
    fail "$name must run exactly one job that finishes, found: $new"
  fi

  # Docker may still be collecting the last lines of output.
  sleep 2
  "${compose[@]}" logs --no-log-prefix taskmanager | tail -n "+$((lines + 1))" \
    | { grep -E '^[-+][IUD]\[' || true; } > "$work/$name.rows"
  if [[ ! -s $work/$name.rows ]]; then
    "${compose[@]}" logs --no-log-prefix taskmanager | tail -n "+$((lines + 1))"
    fail "$name printed no rows"
  fi

  {
    echo "# Recorded from Apache Flink by compat/flink/record.sh. Do not edit."
    echo "# flink: $version"
    echo "# image: $image"
    cat "$work/$name.rows"
  } > "$dir/expected.txt"
  echo "  $(wc -l < "$work/$name.rows") rows"
done
