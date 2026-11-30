#!/bin/sh
# Audit #24: how the lock screen's password check behaves with real PAM, on a
# throwaway account (never on yours).
#   sudo scripts/pam-test.sh [MERIDIAN_LOCK_DEBUG_BINARY]
# Needs root (it creates and deletes a user) and a debug build of
# meridian-lock (`cargo build -p meridian-lock`), whose --check-password
# mode checks a password read from stdin for the user running it.
#
# What it does, in order:
#   1. useradd a user "meridian-pamtest" (no home, nologin shell), random password
#   2. right password                          -> expect Accepted
#   3. three wrong passwords at the lock screen: print the faillock tally
#      and what the right password gives then (information)
#   3b. three failures counted as root (like a console login), then the right
#      password at the lock screen -> expect LockedOut (pam_faillock)
#   4. faillock --reset; chage -d 0 (password expired), right password -> expect PasswordExpired
#   5. always, even on failure: faillock --reset and userdel
set -u
[ "$(id -u)" -eq 0 ] || { echo "run as root: sudo $0"; exit 2; }
[ -f /etc/pam.d/meridian-lock ] || { echo "/etc/pam.d/meridian-lock is missing (install the package)"; exit 2; }
cd "$(dirname "$0")/.." || exit 1
binary=${1:-target/debug/meridian-lock}
user=meridian-pamtest
work=$(mktemp -d /tmp/meridian-pamtest.XXXXXX)

cleanup() {
    faillock --user "$user" --reset 2>/dev/null
    # userdel leaves the tally file; a later run would then behave unlike a
    # fresh account (see the note in STABILIZATION.md, #24).
    rm -f "/run/faillock/$user"
    userdel "$user" 2>/dev/null
    rm -rf "$work"
}
trap cleanup EXIT INT TERM

if id "$user" >/dev/null 2>&1; then echo "user $user already exists; remove it first"; exit 2; fi
useradd -M -s /usr/bin/nologin "$user" || exit 1
password=$(head -c 18 /dev/urandom | base64 | tr -d '/+=')
echo "$user:$password" | chpasswd || exit 1
cp "$binary" "$work/meridian-lock"
chmod 755 "$work" "$work/meridian-lock"

check() { # PASSWORD -> prints the outcome lines
    printf '%s\n' "$1" | runuser -u "$user" -- "$work/meridian-lock" --check-password 2>&1
}
fails=0
expect() { # NAME EXPECTED OUTPUT
    if printf '%s\n' "$3" | grep -q "outcome: $2"; then echo "PASS $1"; else echo "FAIL $1 (wanted $2)"; fails=$((fails + 1)); fi
    printf '%s\n' "$3" | sed 's/^/    /'
}

expect "right password" Accepted "$(check "$password")"

# Three typos at the lock screen. The lock screen runs as the user, not
# root: does pam_faillock count its failures at all?
for i in 1 2 3; do check "wrong-$i" > /dev/null; done
echo "faillock tally after 3 wrong passwords at the lock screen:"
faillock --user "$user" | sed 's/^/    /'
echo "INFO right password after 3 wrong ones at the lock screen:"
check "$password" | sed 's/^/    /'
faillock --user "$user" --reset

# Three failures counted the way a console login or sudo counts them (as
# root). The lock screen must then refuse even the right password and say
# the account is locked for a while.
for i in 1 2 3; do printf 'wrong-%s\n' "$i" | "$work/meridian-lock" --check-password "$user" > /dev/null 2>&1; done
echo "faillock tally after 3 failures counted as root:"
faillock --user "$user" | sed 's/^/    /'
expect "right password while faillock holds the account" LockedOut "$(check "$password")"
faillock --user "$user" --reset
chage -d 0 "$user"
expect "expired password" PasswordExpired "$(check "$password")"

[ "$fails" -eq 0 ] && echo "ALL PASS" || echo "$fails FAILED"
exit "$fails"
