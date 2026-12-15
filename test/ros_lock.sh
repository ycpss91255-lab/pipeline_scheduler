#!/usr/bin/env bash
set -euo pipefail

mkdir -p .ros_ws
work=$(mktemp -d "$PWD/.ros_ws/ros-lock.XXXXXX")
trap 'rm -rf "$work"' EXIT
mkdir "$work/script"
cp -r script/local "$work/script/"
cd "$work"
cp script/local/justfile.local justfile
export PATH="$PWD:$PATH"
ln -s /bin/true docker
ln -sf /bin/true script/local/build.sh
cat >script/local/run.sh <<'RUN'
#!/usr/bin/env bash
set -eu
echo "$JOB start" >>events
if [[ $JOB == first ]]; then
  until [[ -e release ]]; do sleep 0.02; done
fi
echo "$JOB end" >>events
RUN

JOB=first timeout 15 just test-ros >first.log 2>&1 &
first=$!
for ((i=0; i<250; i++)); do
  [[ -s events ]] && break
  sleep 0.02
done
if [[ ! -s events ]]; then
  cat first.log
  echo 'FAIL: first test-ros did not start'
  exit 1
fi

JOB=second timeout 15 just test-ros >second.log 2>&1 &
second=$!
reason='(test-ros|\.ros_ws).*(等待|等候|wait)|(等待|等候|wait).*(test-ros|\.ros_ws)'
for ((i=0; i<250; i++)); do
  grep -q 'second start' events && break
  grep -Eiq "$reason" second.log && break
  sleep 0.02
done
status=0
if grep -Eiq "$reason" first.log; then
  echo 'FAIL: first test-ros printed the waiting reason without waiting'
  status=1
fi
if ! grep -Eiq "$reason" second.log; then
  echo 'FAIL: second test-ros did not explain why it was waiting'
  status=1
fi
if [[ ! -f .ros_ws/.lock ]] || flock -n .ros_ws/.lock true; then
  echo 'FAIL: first test-ros did not hold .ros_ws/.lock'
  status=1
fi
touch release
wait "$first" || { cat first.log; status=1; }
wait "$second" || { cat second.log; status=1; }
if [[ $(cat events) != $'first start\nfirst end\nsecond start\nsecond end' ]]; then
  echo 'FAIL: expected second test-ros to start after first test-ros ended'
  cat events
  status=1
fi
exit "$status"
