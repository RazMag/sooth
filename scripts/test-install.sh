#!/bin/sh
#
# Tries install.sh with made-up releases, a home folder of its own and stand-ins
# for curl, systemctl and podman, so that nothing is downloaded or changed. Above
# all: nobody gets from sooth 1 to sooth 2 without having said so.
#
# Needs `script` (util-linux) for a terminal to answer on.
#
set -eu

here=$(cd -- "$(dirname -- "$0")/.." && pwd)
t=$(mktemp -d)
trap 'rm -rf -- "$t"' EXIT INT TERM
mkdir "$t/bin" "$t/home"
# shellcheck disable=SC2016
hash='$argon2id$v=19$m=19456,t=2,p=1$dGVzdA$dGVzdA'

case "$(uname -m)" in
    x86_64|amd64) target=x86_64-unknown-linux-gnu arch=amd64 ;;
    *) target=aarch64-unknown-linux-gnu arch=arm64 ;;
esac

release() { # release <tag> <asset> <text>
    mkdir -p "$t/releases/$1"
    printf '\177ELF\n%s\n' "$3" >"$t/releases/$1/$2"
    (cd "$t/releases/$1" && sha256sum "$2" >SHA256SUMS)
}
release v1.2.0 "sooth-$target" 'sooth one --git-askpass'
release v2.0.0 "sooth2-$arch" 'sooth 2.0.0'
release v2.1.0 "sooth2-$arch" 'sooth 2.1.0'

cat >"$t/bin/curl" <<'STUB'
#!/bin/sh
for url; do :; done
[ "$1" = -fsSL ] && [ "$2" = -o ] || exit 2
case $url in
    */releases/latest/download/*) file=$LATEST/${url##*/} ;;
    */releases/download/*) file=${url#*/releases/download/} ;;
esac
cp -- "$RELEASES/$file" "$3" 2>/dev/null
STUB
cat >"$t/bin/systemctl" <<'STUB'
#!/bin/sh
[ "$1" != --version ] || echo "systemd $SYSTEMD (made up)"
STUB
cat >"$t/bin/podman" <<'STUB'
#!/bin/sh
echo "podman version $PODMAN"
STUB
# install.sh doesn't run as root, and this may.
cat >"$t/bin/id" <<'STUB'
#!/bin/sh
echo 1000
STUB
chmod +x "$t"/bin/*

export PATH="$t/bin:$PATH" HOME="$t/home" RELEASES="$t/releases" USER=me
export LATEST=v2.0.0 PODMAN=5.4.2 SYSTEMD=257
unset XDG_CONFIG_HOME
sooth=$HOME/.local/bin/sooth
env_file=$HOME/.config/sooth/sooth.env

fail() { echo "FAILED: $1" >&2; cat "$t/out" >&2; exit 1; }
# Without a terminal: a session of its own has none.
quietly() { setsid -w "$here/install.sh" "$@" >"$t/out" 2>&1 </dev/null; }
answering() { # answering <answer> [flags]
    answer=$1
    shift
    echo "$answer" | script -qec "$here/install.sh $*" /dev/null >"$t/out" 2>&1
}
says() { grep -q -- "$1" "$t/out" || fail "it doesn't say: $1"; }
silent_about() { ! grep -q -- "$1" "$t/out" || fail "it says: $1"; }
is() { cmp -s "$sooth" "$t/releases/$1/$2" || fail "$1 isn't what is installed"; }
v1() { rm -rf "$HOME"; mkdir "$HOME"; quietly --version v1.2.0 --hash "$hash" || fail "can't install v1"; is v1.2.0 "sooth-$target"; }

v1
silent_about 'major change'
if quietly; then fail "it went on without a terminal"; fi
says 'no terminal'
says 'upgrading-to-v2.md'
is v1.2.0 "sooth-$target"

answering n || fail "no is an error"
says 'nothing was changed'
is v1.2.0 "sooth-$target"
answering '' || fail "no answer is an error"
is v1.2.0 "sooth-$target"

echo 'SOOTH_COOKIE_SECURE=true' >>"$env_file"
echo 'SOOTH_BIND_ADDR=0.0.0.0:9000' >>"$env_file"
answering y || fail "it doesn't go on after a yes"
is v2.0.0 "sooth2-$arch"
grep -qxF "SOOTH_AUTH_PASSWORD_HASH=$hash" "$env_file" || fail "the password is gone"
grep -qx 'SOOTH_COOKIE_SECURE=true' "$env_file" || fail "a setting is gone"
grep -qx 'SOOTH_BIND_ADDR=0.0.0.0:9000' "$env_file" || fail "the address is gone"
[ "$(stat -c %a "$env_file")" = 600 ] || fail "others can read the password"

# From then on it's an update like any other.
LATEST=v2.1.0 quietly --bind-addr 127.0.0.1:1 || fail "v2 doesn't update"
silent_about 'major change'
is v2.1.0 "sooth2-$arch"
[ "$(grep -c '^SOOTH_BIND_ADDR=' "$env_file")" = 1 ] || fail "two addresses"
grep -qx 'SOOTH_BIND_ADDR=127.0.0.1:1' "$env_file" || fail "the new address isn't there"

# And back.
quietly --version v1.2.0 || fail "it doesn't go back"
is v1.2.0 "sooth-$target"

quietly --upgrade-to-v2 || fail "the flag isn't enough"
is v2.0.0 "sooth2-$arch"
v1
SOOTH_UPGRADE_TO_V2=1 quietly || fail "the variable isn't enough"
is v2.0.0 "sooth2-$arch"

# As long as there is no sooth 2, it's an ordinary update.
v1
LATEST=v1.2.0 quietly || fail "v1 doesn't update to v1"
says 'already matches'

# One that is somewhere else.
v1
if quietly --install-dir "$HOME/other"; then fail "it overlooks a v1 in another folder"; fi

v1
if PODMAN=4.9.3 SYSTEMD=255 quietly; then fail "it went on"; fi
says 'This is podman 4.9.3'
says 'This is systemd 255'
if PODMAN=5.10.0 SYSTEMD=260 quietly; then fail "it went on"; fi
silent_about 'too old'

rm -rf "$HOME"; mkdir "$HOME"
PODMAN=4.9.3 quietly --hash "$hash" || fail "a first install fails"
silent_about 'major change'
says 'warning: .* podman 5.4 or newer'

# A download that isn't what the release says.
echo more >>"$t/releases/v2.1.0/sooth2-$arch"
if LATEST=v2.1.0 quietly; then fail "it takes a damaged download"; fi
says 'checksum mismatch'
is v2.0.0 "sooth2-$arch"

echo "install.sh does what it should"
