#!/usr/bin/env bash
set -euo pipefail

root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
manifest="$root/models.json"
cache=${JACK_VOICE_MODEL_CACHE:-${XDG_CACHE_HOME:-$HOME/.cache}/jack-voice/models}
path="$cache/$(jq -er '.nb_uttale.path' "$manifest")"
bytes=$(jq -er '.nb_uttale.release.bytes' "$manifest")
sha=$(jq -er '.nb_uttale.release.sha256' "$manifest")

verify() {
    [[ -f "$1" && $(wc -c < "$1") -eq "$bytes" && $(sha256sum < "$1") == "$sha  -" ]]
}

github_get() {
    printf 'header = "Authorization: Bearer %s"\n' "$JACK_VOICE_GITHUB_TOKEN" |
        curl --config - --fail --silent --show-error --location --retry 2 "$@"
}

download() {
    local url tag api asset_id
    url=$(jq -er '.nb_uttale.release.url' "$manifest") || return
    if [[ -n ${JACK_VOICE_GITHUB_TOKEN:-} ]]; then
        tag=$(jq -er '.nb_uttale.release.tag' "$manifest") || return
        api=https://api.github.com/repos/jack-for-work/jack-voice
        asset_id=$(github_get "$api/releases/tags/$tag" |
            jq -er --arg name "${url##*/}" '.assets[] | select(.name == $name) | .id') || return
        github_get -H 'Accept: application/octet-stream' --max-filesize "$bytes" \
            --output "$temporary" "$api/releases/assets/$asset_id"
    else
        curl --fail --silent --show-error --location --retry 2 --max-filesize "$bytes" \
            --output "$temporary" "$url"
    fi
}

mkdir -p -- "$(dirname -- "$path")"
if ! verify "$path"; then
    temporary=$(mktemp -- "$(dirname -- "$path")/.east-written.XXXXXX")
    trap 'if [[ -e "$temporary" ]]; then unlink -- "$temporary"; fi' EXIT
    if ! download; then
        echo 'Could not download NB Uttale. Anonymous downloads work once the repository is public. While it is private, set JACK_VOICE_GITHUB_TOKEN to a token with repository contents access.' >&2
        exit 1
    fi
    if ! verify "$temporary"; then
        echo 'NB Uttale release asset failed size or SHA-256 verification' >&2
        exit 1
    fi
    chmod 0644 -- "$temporary"
    mv -fT -- "$temporary" "$path"
else
    chmod 0644 -- "$path"
fi
printf '%s\n' "$(realpath -- "$path")"
