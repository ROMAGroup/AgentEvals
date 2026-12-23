#!/usr/bin/env bash
# Runs trials with the answers kept away from the agents: docs/replay-run.md, docs/real-work.md.
# Root, in a throwaway container only: it mounts over the clones and blocks
# GitHub for the whole machine until `unhide`. Agents are root too, so this
# stops an agent that looks around, not one set on getting in.
set -euo pipefail

root=${AGENTEVALS_ROOT:-$(realpath "$(dirname "$0")/..")}
repos=$(dirname "$root")
lab=/srv/lab # answers, finished folders and the id list; hidden from agents
work=/work   # one folder per running trial, and a copy of this script
self=$work/replay-lab.sh
hosts="github.com api.github.com raw.githubusercontent.com codeload.github.com gist.github.com"
hidden=("$lab" "$root")
for r in dashboard developmenthandbook driftlight rivet sourcecontrol about junkmaxxer rivetwebsite website .github; do hidden+=("$repos/$r"); done
port=$(sed -nE 's#^https?://([^@/]*@)?(127\.0\.0\.1|localhost):([0-9]+)/?$#\3#p' <<<"${HTTPS_PROXY:-${https_proxy:-}}")
reject=(OUTPUT -o lo -p tcp --dport "${port:-0}" -j REJECT --reject-with tcp-reset)

# Runs a command where the hidden folders can be seen; agents still can't.
see() {
  (cd / && unshare -m --propagation private bash -c '
    n=$1; shift; for d in "${@:1:n}"; do ! mountpoint -q "$d" || umount "$d"; done
    shift "$n"; cd "$AGENTEVALS_ROOT"; exec "$@"' _ "${#hidden[@]}" "${hidden[@]}" "$@")
}

# Agents leave patches and scripts in /tmp: a later one could read them.
# Only what was there before `hide` stays, so don't grade meanwhile.
clear_tmp() {
  local k
  mkdir -p "$lab/tmp-left"
  while IFS= read -r -d '' k; do
    grep -qzxF -- "$k" "$lab/tmp-keep" || mv -- "/tmp/$k" "$lab/tmp-left/$(date +%s%N)-$k"
  done < <(find /tmp -mindepth 1 -maxdepth 1 -printf '%f\0')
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
      clear_tmp ;;
    out) # out DIR ID...: hands trials of `harness work` to their agents
      for k in "${@:3}"; do mv -- "$2/$k" "$work/$k"; done ;;
    back) # back DIR ID...: and takes them back, without what they built
      for k in "${@:3}"; do
        # `target` only beside a Cargo.toml, as grading reads it: elsewhere it is code.
        find "$work/$k/repo" -type d \( -name node_modules -o -name target -execdir test -f Cargo.toml \; \) -prune -exec rm -rf {} +
        mv -- "$work/$k" "$2/$k"
      done
      clear_tmp ;;
    grade) # grade CASE ID... [-- options of harness replay grade]
      c=$2; shift 2; local dirs=()
      while [ $# -gt 0 ] && [ "$1" != -- ]; do dirs+=("$lab/held/$1/repo"); shift; done
      [ $# -eq 0 ] || shift
      "$h" replay grade "$c" "${dirs[@]}" "$@" ;;
    diff) "$h" replay diff "$2" "$lab/held/$3/repo" ;;
  esac
}

show() { # undoes `hide`
  # -l: a shell started in a covered folder holds the cover, and is no reason to stop.
  for d in "${hidden[@]}"; do ! mountpoint -q "$d" || umount -l "$d"; done
  [ -z "$port" ] || ! iptables -C "${reject[@]}" 2>/dev/null || iptables -D "${reject[@]}"
  grep -v '# replay-lab$' /etc/hosts >"$work/hosts"; cat "$work/hosts" >/etc/hosts; rm "$work/hosts"
}

export AGENTEVALS_ROOT=$root
case ${1:-} in
  hide)
    mkdir -p "$lab/bin" "$lab/held" "$work"
    cp "$root/crates/harness/target/release/harness" "$lab/bin/"
    # The rules every agent gets after the case's own text.
    sed -n '/^<!-- rules -->$/,/^<!-- end -->$/p' "$root/docs/replay-run.md" | sed '1,2d;$d' | sed '$d' >"$lab/rules.md"
    [ -s "$lab/rules.md" ] || { echo "no rules in docs/replay-run.md"; exit 1; }
    find /tmp -mindepth 1 -maxdepth 1 -printf '%f\0' >"$lab/tmp-keep"
    # The repo is about to be covered, and this script with it.
    sed "s#^root=.*#root=\${AGENTEVALS_ROOT:-$root}#" "$0" >"$self.new"; chmod +x "$self.new"; mv "$self.new" "$self"
    for d in "${hidden[@]}"; do [ ! -d "$d" ] || mount -t tmpfs -o size=1m none "$d"; done
    [ -z "$port" ] || iptables -I "${reject[@]}"
    for h in $hosts; do echo "0.0.0.0 $h # replay-lab" >>/etc/hosts; done
    # Any answer at all, an error page too, means the block isn't there.
    for h in $hosts; do
      if curl -sm 10 -o /dev/null "https://$h" || curl -sm 10 --noproxy '*' -o /dev/null "https://$h"; then
        show; echo "$h still answers: nothing is hidden, start no agent" >&2; exit 1
      fi
    done
    echo "hidden; from now on use $self" ;;
  unhide) show; echo "visible" ;;
  see) shift; see "$@" ;;
  new | end | out | back | grade | diff) see "$BASH" "$(realpath "$0")" inside "$@" ;;
  inside) shift; inside "$@" ;;
  *) echo "usage: replay-lab.sh hide | new ROUND \"MODEL...\" CASE... | end ID... | out DIR ID... | back DIR ID... | grade CASE ID... [-- OPTIONS] | diff CASE ID | see COMMAND | unhide"; exit 2 ;;
esac
