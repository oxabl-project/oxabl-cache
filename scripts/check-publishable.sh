#!/usr/bin/env bash

set -euo pipefail

# publish-workspace.sh skips every version crates.io already has, so a crate it
# publishes resolves an unbumped workspace dependency from crates.io, not from
# this tree. A change that a dependent needs (a new feature or API) but that
# did not bump the dependency then fails only at publish time. This packages
# each crate against crates.io to find that on the release PR instead.
#
# A crate whose workspace dependency is at a version crates.io does not have
# yet is skipped: the release publishes that dependency first, so crates.io
# cannot stand in for it here.

readonly USER_AGENT='oxabl-cache-release-ci (https://github.com/oxabl-project/oxabl-cache)'

# Echoes yes when crates.io has the version, no when it does not.
on_crates_io() {
    local package="$1" version="$2" status
    status="$(
        curl \
            --silent \
            --output /dev/null \
            --write-out '%{http_code}' \
            --user-agent "$USER_AGENT" \
            "https://crates.io/api/v1/crates/${package}/${version}"
    )"
    case "$status" in
        200) echo yes ;;
        404) echo no ;;
        *)
            echo "check-publishable: crates.io returned HTTP ${status} for ${package}@${version}." >&2
            return 1
            ;;
    esac
}

main() {
    local metadata package dependency version present
    local -a packaged=() skipped=()

    metadata="$(cargo metadata --no-deps --format-version 1 --locked)"

    # The list and order of publish-workspace.sh.
    while read -r package; do
        local unpublished=''
        # Workspace dependencies that a packaged manifest keeps: a path
        # dependency without a version (req "*") is dropped by cargo package.
        while IFS=$'\t' read -r dependency version; do
            [[ -n "$dependency" ]] || continue
            present="$(on_crates_io "$dependency" "$version")"
            if [[ "$present" == no ]]; then
                unpublished+="${unpublished:+, }${dependency}@${version}"
            fi
        done < <(
            jq -r --arg name "$package" '
                (.packages | map({key: .name, value: .version}) | from_entries) as $versions
                | .packages[] | select(.name == $name) | .dependencies[]
                | select(.path != null and .req != "*")
                | [.name, $versions[.name]] | @tsv
            ' <<<"$metadata" | sort -u
        )

        if [[ -n "$unpublished" ]]; then
            echo "check-publishable: skipping ${package}: crates.io does not have ${unpublished} yet."
            skipped+=("$package")
            continue
        fi

        echo "check-publishable: packaging ${package} against crates.io."
        if ! cargo package --no-verify --locked -p "$package"; then
            echo "check-publishable: ${package} does not package against crates.io's versions of its workspace dependencies. If it needs a change in one of them, that change must be a feat or fix commit so release-please bumps it (RELEASING.md)." >&2
            return 1
        fi
        packaged+=("$package")
    done < <(jq -r '.packages[] | select(.publish != []) | .name' <<<"$metadata")

    echo "check-publishable: packaged ${packaged[*]:-nothing}; skipped ${skipped[*]:-nothing}."
}

main "$@"
