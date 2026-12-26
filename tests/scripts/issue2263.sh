#!/usr/bin/env bash
# Git Bash: bash issue2263.sh ./winuxcmd.exe
# Reference only: bash issue2263.sh --gnu
set -eu
export LC_ALL=C
if [[ $# != 1 ]]; then echo "usage: bash $0 ./winuxcmd.exe | --gnu" >&2; exit 2; fi
target=$1
if [[ $target != --gnu ]]; then
  [[ $target == */* && -f $target && -x $target ]] || { echo 'Specify an executable with its path' >&2; exit 2; }
  [[ $target == /* ]] || target=$PWD/$target
fi
printf 'target=%s\n' "$target"
tmp=$(/usr/bin/mktemp -d)
trap 'cd / && /usr/bin/rm -rf -- "$tmp"' EXIT
cd "$tmp"
/usr/bin/seq 1 1500000 > big
printf '1\n' > one
failed=0
check() {
  local mode=$1 expected=$2 diagnostic=$3 app=$4
  shift 4
  local -a cmd=("$target" "$app" "$@") status
  if [[ $target == --gnu ]]; then
    cmd=(/usr/bin/env --default-signal=PIPE "/usr/bin/$app" "$@")
  fi
  local want=one
  set +e
  case $mode in
    inherited) "${cmd[@]}" 2>err | /usr/bin/head -1 >out ;;
    disk) "${cmd[@]}" <big 2>err | /usr/bin/head -1 >out ;;
    full) want=big; "${cmd[@]}" <big 2>err | /usr/bin/cat >out ;;
  esac
  status=("${PIPESTATUS[@]}")
  set -e
  local ok=PASS
  [[ ${status[*]} == "$expected 0" ]] || ok=FAIL
  /usr/bin/cmp -s "$want" out || ok=FAIL
  if [[ $diagnostic == missing ]]; then
    /usr/bin/grep -Fq 'missing-2263.txt' err || ok=FAIL
  else
    [[ ! -s err ]] || ok=FAIL
  fi
  printf '%s %s %s %s PIPESTATUS=[%s] expected=[%s 0] stderr=%s bytes\n' "$ok" "$mode" "$app" "$*" "${status[*]}" "$expected" "$(/usr/bin/wc -c <err)"
  if [[ $ok == FAIL ]]; then failed=1; /usr/bin/head -c 512 err >&2; fi
}
check full 0 quiet tail -n +1 big
check inherited 141 quiet tail -n +1 big
check disk 141 quiet tail -n +1 big
check inherited 141 quiet cat big
# #2268 retains the pre-existing nonzero applet status and captured diagnostic.
# GNU dies from SIGPIPE even after reporting the missing operand.
rc=1
if [[ $target == --gnu ]]; then rc=141; fi
check inherited "$rc" missing cat missing-2263.txt big
exit "$failed"
