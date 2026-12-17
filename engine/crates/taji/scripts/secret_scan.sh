#!/usr/bin/env bash
set -euo pipefail

# Refuses a release tree that carries a secret: exits 1 naming the variable and the file, never the value.
# Scans for every environment variable and every repo .env value named like a key, secret, token or password;
# a value under 12 chars is too common to mean a leak.
#   bash engine/crates/taji/scripts/secret_scan.sh <dir>

dir="${1:?usage: secret_scan.sh <dir>}"
env_file="$(dirname "$0")/../../../../.env"
# The names a secret goes by; report.rs's SECRET_NAMES is the same pattern (a test holds them equal).
names='KEY|SECRET|TOKEN|PASSWORD'

hit=0
named() { # name: matches $names, any case
    shopt -s nocasematch
    [[ "$1" =~ $names ]]; local r=$?
    shopt -u nocasematch
    return $r
}
scan() {
    local name="$1" value="$2" file
    [[ ${#value} -ge 12 ]] || return 0
    while IFS= read -r file; do
        echo "secret_scan: $name in $file" >&2
        hit=1
    done < <(grep -rlaF -- "$value" "$dir" || true)
}

while IFS= read -r name; do
    named "$name" && scan "$name" "${!name}"
done < <(compgen -e)
if [[ -f "$env_file" ]]; then
    while IFS= read -r line; do
        line="${line#export }"
        [[ "$line" =~ ^([A-Za-z_][A-Za-z0-9_]*)=(.*)$ ]] || continue
        name="${BASH_REMATCH[1]}" value="${BASH_REMATCH[2]}"
        named "$name" || continue
        value="${value%\"}" value="${value#\"}" value="${value%\'}" value="${value#\'}"
        scan "$name" "$value"
    done < "$env_file"
fi
exit "$hit"
