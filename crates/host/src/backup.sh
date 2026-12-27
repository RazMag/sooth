# Backs up volumes, or restores one. Runs as a service of its own, so that the containers
# are started again even if sooth or the connection to it is gone.
#
# What it says on standard output is read by backups.rs: a word and what it's about.
# The last line on standard error is why it didn't work.
folder=$1      # where the backups are, or nothing for the usual one
restore=$2     # the file to restore, or nothing
first=$3       # yes to back up what is in there before
volumes=$4     # one on each line, as all that follow
users=$5       # the services whose quadlets use them
ours=$6        # the services of all quadlets

trap '' PIPE
umask 077
set -f
export LC_ALL=C.UTF-8
nl='
'
stopped=
folder=${folder:-$HOME/sooth-backups}

say() { printf '%s\n' "$*" 2>/dev/null; }

# Whoever was stopped is started again, unless there is a reason not to.
fail() {
  up_again
  printf '%s\n' "$1" >&2 2>/dev/null
  exit "${2:-1}"
}

# Files in a volume belong to users that only exist in podman's namespace.
in_podman() {
  if [ "$(id -u)" = 0 ]; then "$@"; else podman unshare "$@"; fi
}

# Podman's own words, without what it only warns of.
words() { printf %s "${1##*Error: }"; }

size() { numfmt --to=si --suffix=B "$1"; }

running() { systemctl --user list-units --type=service --state=active --plain --no-legend --full | cut -d' ' -f1 | sort; }

# The running containers that use one of them: name, pod and service.
who() {
  for v in $volumes; do
    podman ps --filter "volume=$v" --format '{{.Names}}|{{.Pod}}|{{index .Labels "PODMAN_SYSTEMD_UNIT"}}' || return
  done
}
who_failed() { words "$(who 2>&1 >/dev/null)"; }

# With what someone has chosen, or nothing.
check_folder() {
  # Only the usual one is made here: another one may be on a disk that isn't connected.
  [ -n "$1" ] || problem=$(mkdir -p -- "$folder" 2>&1) || fail "$problem"
  [ -d "$folder" ] || fail "there is no folder $folder"
  mine=$folder/.sooth-$(uname -n)
  # Something can be left of one that was cut off.
  for v in $volumes; do rm -f -- "$mine-$v.part"; done
  problem=$( (: > "$mine.part") 2>&1) || fail "can't write to $folder: ${problem##*: }"
  rm -f -- "$mine.part"
  needed=0
  for v in $volumes; do
    [ -z "$copies" ] || needed=$((needed + $(used "$v")))
  done
  free=$(room "$folder")
  [ "$needed" -le "$free" ] || fail "there isn't enough room in $folder: $(size "$needed") are needed, and $(size "$free") are free"
}

place() { podman volume inspect --format '{{.Mountpoint}}' -- "$1"; }
used() { in_podman du -s --apparent-size -B1 -- "$(place "$1")" 2>/dev/null | cut -f1 | grep . || echo 0; }
room() { df --output=avail -B1 -- "$1" | tail -n1 | tr -d ' '; }

stop() {
  before=$(running)
  asked=
  for s in $users; do
    case $(systemctl --user show -p ActiveState --value -- "$s") in
      active | activating | reloading | refreshing) asked="$asked$s$nl" ;;
    esac
  done
  if [ -n "$asked" ]; then
    say stopping
    stopped=$asked
    problem=$(systemctl --user stop -- $asked 2>&1) || fail "$problem"
    # One that was killed because it took too long counts as failed.
    systemctl --user reset-failed -- $asked 2>/dev/null
    # Others can go down with them: a pod, or whoever needs one of them.
    after=$(running)
    for s in $before; do
      case "$nl$ours$nl" in *"$nl$s$nl"*) ;; *) continue ;; esac
      case "$nl$after$nl$stopped" in *"$nl$s$nl"*) continue ;; esac
      stopped="$stopped$s$nl"
    done
  fi
  nobody
}

# A copy of what is just being written can't be trusted.
nobody() {
  left=$(who 2>/dev/null) || fail "$(who_failed)"
  [ -z "$left" ] || fail "${left%%|*} is running and uses it"
}

up_again() {
  [ -n "$stopped" ] || return 0
  say starting
  systemctl --user reset-failed -- $stopped 2>/dev/null
  # Whether they are well is looked at afterwards.
  systemctl --user start -- $stopped 2>/dev/null
  for s in $stopped; do say "started $s"; done
  stopped=
}

copy() {
  for v in $volumes; do
    say "copying $v"
    part=$mine-$v.part
    # Podman makes files that everyone can read, but leaves alone who may read this one.
    : > "$part"
    problem=$(in_podman sh -c '
      podman volume mount "$1" >/dev/null || exit
      podman volume export --output "$2" "$1"
      r=$?
      podman volume unmount "$1" >/dev/null
      exit $r' sh "$v" "$part" 2>&1 && sync -- "$part" 2>&1) || { rm -f -- "$part"; fail "$(words "$problem")"; }
    left=$(who 2>/dev/null) && [ -z "$left" ] || { rm -f -- "$part"; fail "${left%%|*} was started meanwhile, so the copy may not be whole"; }
    while file=$v-$(date +%Y-%m-%d-%H%M%S).tar && [ -e "$folder/$file" ]; do sleep 1; done
    problem=$(mv -- "$part" "$folder/$file" 2>&1) || { rm -f -- "$part"; fail "$problem"; }
    say "made $file"
  done
}

say checking
for v in $volumes; do
  problem=$(place "$v" 2>&1) || fail "$(words "$problem")"
done
found=$(who 2>/dev/null) || fail "$(who_failed)"
while IFS='|' read -r name pod service; do
  [ -n "$name" ] || continue
  if [ -n "$service" ]; then
    case "$nl$users$nl" in *"$nl$service$nl"*) ;; *) users="$users$nl$service" ;; esac
  elif [ -z "$pod" ]; then
    fail "$name uses it and isn't run by systemd: stop it first"
  fi
done <<END
$found
END

if [ -z "$restore" ]; then
  copies=yes
  check_folder "$1"
  stop
  copy
  up_again
  exit 0
fi

v=$volumes
[ -f "$folder/$restore" ] || fail "there is no file $folder/$restore"
problem=$(tar -tf "$folder/$restore" 2>&1 >/dev/null) || fail "$restore can't be read: $(printf %s "$problem" | head -n1)"
# Tar doesn't mind if the end is missing. There are always two empty blocks.
[ "$(tail -c 1024 -- "$folder/$restore" | tr -d '\0' | wc -c)" = 0 ] || fail "$restore isn't whole: its end is missing"
needed=$(stat -L -c %s -- "$folder/$restore")
free=$(($(room "$(place "$v")") + $(used "$v")))
[ "$needed" -le "$free" ] || fail "there isn't enough room for the volume: $(size "$needed") are needed, and $(size "$free") are free"
copies=$first
[ "$first" != yes ] || check_folder "$1"
stop
[ "$first" != yes ] || copy
say "restoring $v"
# From here on nothing may start with half of its data.
problem=$(in_podman sh -c '
  at=$(podman volume mount "$1") || exit
  find "$at" -mindepth 1 -delete && podman volume import "$1" "$2"
  r=$?
  podman volume unmount "$1" >/dev/null
  exit $r' sh "$v" "$folder/$restore" 2>&1) || {
  down=$stopped stopped=
  for s in $down; do say "down $s"; done
  fail "$(words "$problem")" 3
}
up_again
