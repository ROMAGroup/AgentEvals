#!/usr/bin/env bash
# Runs replay trials so the agents can't reach the answers: docs/replay-run.md.
# Root, in a throwaway container only: it mounts over the clones and blocks
# GitHub for the whole machine until `unhide`.
set -euo pipefail

root=${AGENTEVALS_ROOT:-/home/user/agentevals}
repos=$(dirname "$root")
lab=/srv/lab # answers, finished folders and the id list; hidden from agents
work=/work   # one folder per running trial
hosts="github.com api.github.com raw.githubusercontent.com codeload.github.com gist.github.com"
hidden=("$lab" "$root")
for r in dashboard developmenthandbook driftlight rivet sourcecontrol; do hidden+=("$repos/$r"); done
port=$(sed -nE 's#^https?://(127\.0\.0\.1|localhost):([0-9]+)/?$#\2#p' <<<"${HTTPS_PROXY:-}")
reject=(OUTPUT -o lo -p tcp --dport "${port:-0}" -j REJECT --reject-with tcp-reset)

# Runs a command where the hidden folders can be seen; agents still can't.
see() {
  (cd / && unshare -m --propagation private bash -c '
    n=$1; shift; for d in "${@:1:n}"; do ! mountpoint -q "$d" || umount "$d"; done
    shift "$n"; cd "$AGENTEVALS_ROOT"; exec "$@"' _ "${#hidden[@]}" "${hidden[@]}" "$@")
}

inside() { # subcommands that run where the clones can be seen
  local h=$lab/bin/harness k c
  case $1 in
    new) # new ROUND "MODEL..." CASE...
      for c in "${@:4}"; do
        for m in $(shuf -e $3); do
          k=$(od -An -N3 -tx1 /dev/urandom | tr -d ' \n')
          mkdir -p "$work/$k"
          "$h" replay prepare "$c" --to "$work/$k/repo" >"$work/$k/task"
          { printf '# Task\n\nThe folder is %s/%s/repo.\n\n' "$work" "$k"
            cat "$work/$k/task"; sed "s#WORK#$work#g" "$lab/rules.md"; } >"$work/$k/TASK.md"
          rm "$work/$k/task"
          printf '%s\t%s\t%s\t%s\n' "$k" "$c" "$m" "$2" | tee -a "$lab/trials.tsv"
        done
      done ;;
    end) # end ID...: keeps the folders where later agents can't read them
      for k in "${@:2}"; do
        mkdir -p "$lab/held/$k"
        tar -C "$work/$k" --exclude=target --exclude=node_modules -cf - repo | tar -C "$lab/held/$k" -xf -
        rm -rf "${work:?}/${k:?}"
      done
      mkdir -p "$lab/tmp-left"
      # Agents leave patches and scripts in /tmp: a later one could read them.
      find /tmp -mindepth 1 -maxdepth 1 -newer "$lab/rules.md" ! -name 'claude*' ! -name 'cc-*' \
        ! -name '*env*' ! -name 'replay-*' -exec sh -c 'mv "$1" "$2/$(date +%s%N)-${1##*/}"' _ {} "$lab/tmp-left" \; ;;
    grade) # grade CASE ID... [-- options of harness replay grade]
      c=$2; shift 2; local dirs=()
      while [ $# -gt 0 ] && [ "$1" != -- ]; do dirs+=("$lab/held/$1/repo"); shift; done
      [ $# -eq 0 ] || shift
      "$h" replay grade "$c" "${dirs[@]}" "$@" ;;
    diff) "$h" replay diff "$2" "$lab/held/$3/repo" ;;
  esac
}

export AGENTEVALS_ROOT=$root
case ${1:-} in
  hide)
    mkdir -p "$lab/bin" "$lab/held" "$work"
    cp "$root/crates/harness/target/release/harness" "$lab/bin/"
    # The rules every agent gets after the case's own text.
    sed -n '/^<!-- rules -->$/,/^<!-- end -->$/p' "$root/docs/replay-run.md" | sed '1,2d;$d' | sed '$d' >"$lab/rules.md"
    [ -s "$lab/rules.md" ] || { echo "no rules in docs/replay-run.md"; exit 1; }
    for d in "${hidden[@]}"; do [ ! -d "$d" ] || mount -t tmpfs -o size=1m none "$d"; done
    [ -z "$port" ] || iptables -I "${reject[@]}"
    for h in $hosts; do echo "0.0.0.0 $h # replay-lab" >>/etc/hosts; done
    ! curl -sfm 10 -o /dev/null https://github.com || { echo "GitHub is still reachable"; exit 1; }
    echo "hidden" ;;
  unhide)
    for d in "${hidden[@]}"; do ! mountpoint -q "$d" || umount "$d"; done
    [ -z "$port" ] || iptables -D "${reject[@]}"
    grep -v '# replay-lab$' /etc/hosts >/tmp/hosts.$$; cat /tmp/hosts.$$ >/etc/hosts; rm /tmp/hosts.$$
    echo "visible" ;;
  see) shift; see "$@" ;;
  new | end | grade | diff) see "$BASH" "$(realpath "$0")" inside "$@" ;;
  inside) shift; inside "$@" ;;
  *) echo "usage: replay-lab.sh hide | new ROUND \"MODEL...\" CASE... | end ID... | grade CASE ID... [-- OPTIONS] | diff CASE ID | see COMMAND | unhide"; exit 2 ;;
esac
