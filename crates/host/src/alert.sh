#!/bin/sh
# Written by sooth, and replaced when alerts are set up again. Tells someone that
# a service has failed. sooth-alert@.service runs it, whether or not sooth does.
# Where the message goes is in alert.conf, next to this file.

. "${0%/*}/alert.conf" || exit

escape() { printf %s "$1" | sed 's/[\\"]/\\&/g'; }

# The address and the token can be secrets, so curl doesn't get them as arguments.
send() {
  title=$1 text=$2
  shift 2
  if [ "$kind" = ntfy ]; then
    set -- "$@" -H "Title: $title" -H 'Priority: high' -H 'Tags: warning' --data-binary "$text"
  else
    # Services want the text under different names.
    t=$(escape "$title") m=$(escape "$text")
    set -- "$@" -H 'Content-Type: application/json' \
      --data-binary "{\"title\":\"$t\",\"message\":\"$m\",\"text\":\"$t. $m\",\"content\":\"$t. $m\"}"
  fi
  {
    printf 'url = "%s"\n' "$url"
    [ -z "$token" ] || printf 'header = "Authorization: Bearer %s"\n' "$token"
  } | curl --silent --show-error --fail --globoff --proto =http,https --output /dev/null --config - "$@"
}

here=$(uname -n)
if [ "$1" = --test ]; then
  send "Test from $here" 'Alerts work. The next one is about something that has failed.' --max-time 15
  exit
fi

unit=$1 name=${1%.service}
show() { systemctl --user show --timestamp="${2:-unix}" --property="$1" --value -- "$unit"; }
# At boot there may be no network yet.
tell() { send "$1" "$2" --max-time 30 --retry 10 --retry-all-errors; }

# Someone has stopped it, and it had to be killed. That fails too, but then the
# command that stops it began before it ended.
time='[0-9-]* [0-9:.]* UTC'
stop=$(show ExecStop us+utc | sed -n "s/.*start_time=\[[^]]*\($time\)\].*/\1/p" | head -n 1)
end=$(show ExecMainExitTimestamp us+utc | sed -n "s/.*\($time\)\$/\1/p")
if [ -n "$stop" ] && [ -n "$end" ] && expr "$stop" \< "$end" >/dev/null; then exit 0; fi
case ${MONITOR_SERVICE_RESULT:-$(show Result)} in
  success) why="It wasn't started, because something it needs has failed." rest= ;;
  *) why="Systemd says: ${MONITOR_SERVICE_RESULT:-$(show Result)}." rest=" It isn't running." ;;
esac

# Until it's clear whether it comes back.
sleep "${WAIT:-10}"
case $(show ActiveState) in
  failed | inactive)
    tell "$name failed on $here" "$why$rest"
    exit
    ;;
esac
# Systemd counts only its own restarts. After any other, someone is looking at it.
[ "$(show SubState)" = auto-restart ] || [ "$(show NRestarts)" != 0 ] || exit 0
tell "$name failed on $here" "$why It's being restarted." || exit

# While this runs, systemd doesn't start it again. So there is only one message,
# however often it fails before it stays up.
while sleep "${WAIT:-30}"; do
  case $(show ActiveState) in
    active)
      since=$(show ActiveEnterTimestamp | tr -d @)
      [ $(($(date +%s) - since)) -lt 600 ] || exit 0
      ;;
    failed)
      tell "$name is down on $here" 'Systemd has stopped trying to restart it.'
      exit
      ;;
    activating | deactivating | reloading) ;;
    *) exit 0 ;;
  esac
done
