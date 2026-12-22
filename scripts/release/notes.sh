#!/usr/bin/env bash
# Prints the Markdown body of the GitHub Release for a version: the install and
# verify commands, the changes since the previous release grouped by pull request
# label and Conventional Commit type and sorted by scope, with the author and
# pull request of each change, what each breaking change asks of users, and the
# first-time contributors. A stable release
# compares with the previous stable release; a prerelease compares with the
# previous tag. The first release has no previous one and lists no changes.
#
# The repository needs the full history and tags. GH_TOKEN (or a gh login) reads
# pull request numbers, labels and new contributors from the GitHub API, and
# GITHUB_REPOSITORY selects the repository (default: ViGrise/kimquy).
#
# Usage: scripts/release/notes.sh <version> <release-dir>
set -euo pipefail
if [[ $# -ne 2 ]]; then
  echo "usage: $0 <version> <release-dir>" >&2
  exit 2
fi

version="$1"
release_dir="$2"
repo="${GITHUB_REPOSITORY:-ViGrise/kimquy}"
image="ghcr.io/${repo,,}"
tag="v$version"
docs="https://github.com/$repo/blob/$tag/docs"

git rev-parse --verify --quiet "refs/tags/$tag" >/dev/null || {
  echo "Tag $tag does not exist" >&2
  exit 1
}
exclude=()
[[ "$version" == *-* ]] || exclude=(--exclude 'v*-*')
previous="$(git describe --tags --abbrev=0 --match 'v[0-9]*' "${exclude[@]}" "$tag^" 2>/dev/null || true)"

# The compare API maps each commit to the GitHub account that authored it. A
# commit whose email has no GitHub account shows its author name.
declare -A authors=()
while IFS=$'\t' read -r sha login; do
  authors[$sha]="$login"
done < <([[ -z "$previous" ]] || gh api --paginate "repos/$repo/compare/$previous...$tag?per_page=100" \
  -q '.commits[] | "\(.sha)\t\(.author.login // "")"')

author() {
  local sha="$1"
  if [[ -n "${authors[$sha]:-}" ]]; then
    printf '@%s' "${authors[$sha]}"
  else
    git log -1 --format=%an "$sha"
  fi
}

# Squash merges end the subject with (#NN). Other commits get the number of
# their pull request from the API, or the short commit hash when none exists.
reference() {
  local sha="$1" subject="$2" number
  if [[ "$subject" =~ \(#([0-9]+)\)$ ]]; then
    printf '#%s' "${BASH_REMATCH[1]}"
    return
  fi
  number="$(gh api "repos/$repo/commits/$sha/pulls" -q '.[0].number // empty' 2>/dev/null || true)"
  if [[ -n "$number" ]]; then
    printf '#%s' "$number"
  else
    printf '%s' "${sha:0:7}"
  fi
}

# The groups of the Changes section, in display order. A change goes to the
# first group that matches it: label:<name> matches a pull request with that
# label, breaking matches a breaking change, a commit type matches that
# Conventional Commit type and other matches every change.
change_groups=(
  "label:security|Security fixes"
  "breaking|Breaking changes"
  "label:deprecation|Deprecations"
  "label:performance|Performance"
  "label:dependencies|Dependency updates"
  "feat|Features"
  "fix|Fixes"
  "docs|Documentation"
  "other|Other changes"
)

# Prints the labels of a pull request reference, one per line. A commit without
# a pull request has no labels.
labels() {
  local ref="$1"
  [[ "$ref" == \#* ]] || return 0
  gh api "repos/$repo/issues/${ref#\#}/labels" -q '.[].name'
}

# Prints what a breaking change asks of users, from the BREAKING CHANGE
# paragraph of its commit, on one line.
breaking_text() {
  git log -1 --format=%B "$1" |
    sed -nE '/^BREAKING[ -]CHANGE:/,/^$/p' |
    sed -E 's/^BREAKING[ -]CHANGE: *//' |
    tr '\n' ' ' | sed -E 's/ +$//'
}

declare -A groups=()
position=0
breaking=0
while IFS=$'\t' read -r sha subject; do
  ref="$(reference "$sha" "$subject")"
  [[ "$subject" =~ ^(.*)\ \(#[0-9]+\)$ ]] && subject="${BASH_REMATCH[1]}"
  subject="${subject% \[skip ci\]}"
  type="other" scope="" bang="" description="$subject"
  if [[ "$subject" =~ ^([a-z]+)(\(([^\)]+)\))?(!)?:\ (.+)$ ]]; then
    type="${BASH_REMATCH[1]}" scope="${BASH_REMATCH[3]}" bang="${BASH_REMATCH[4]}"
    description="${BASH_REMATCH[5]}"
  fi
  is_breaking=0
  if [[ -n "$bang" ]] || git log -1 --format=%B "$sha" | grep -Eq '^BREAKING[ -]CHANGE:'; then
    is_breaking=1
    breaking=1
  fi
  pr_labels=$'\n'"$(labels "$ref")"$'\n'
  group=""
  for entry in "${change_groups[@]}"; do
    match="${entry%%|*}"
    case "$match" in
      label:*) [[ "$pr_labels" == *$'\n'"${match#label:}"$'\n'* ]] ;;
      breaking) ((is_breaking)) ;;
      other) true ;;
      *) [[ "$type" == "$match" ]] ;;
    esac && {
      group="$match"
      break
    }
  done
  # Each entry starts with its scope and commit position as sort keys. "~"
  # sorts after every scope, so items without a scope come last.
  position=$((position + 1))
  detail=""
  ((is_breaking)) && detail="$(breaking_text "$sha")"
  groups[$group]+="${scope:-~}"$'\t'"$position"$'\t'"- ${scope:+**$scope:** }${description^} ($(author "$sha") $ref)${detail:+. ${detail^}}"$'\n'
done < <([[ -z "$previous" ]] || git log --reverse --format='%H%x09%s' "$previous..$tag")

# GitHub's generated notes name the first-time contributors of the release.
new_contributors="$([[ -z "$previous" ]] || gh api -X POST "repos/$repo/releases/generate-notes" \
  -f tag_name="$tag" -f previous_tag_name="$previous" -q .body |
  grep -E '^\* @[^ ]+ made their first contribution in ' || true)"

if ((breaking)); then
  cat <<EOF
> [!IMPORTANT]
> This release has breaking changes. Read them below before you upgrade from ${previous#v}.

EOF
fi

cat <<EOF
## Install

\`\`\`bash
curl -fsSL https://github.com/$repo/releases/download/$tag/install.sh | VERSION=$tag bash
\`\`\`

\`\`\`powershell
\$env:VERSION = '$tag'; irm https://github.com/$repo/releases/download/$tag/install.ps1 | iex
\`\`\`

Container images for Linux amd64 and arm64 are \`$image:$version\` (Alpine) and \`$image:$version-debian\` (Debian). See [installation]($docs/installation.md) for the packages and archives below.

## Verify

EOF
if [[ -f "$release_dir/SHA256SUMS.asc" ]]; then
  cat <<'EOF'
```bash
gpg --import kimquy-release-key.asc
gpg --verify SHA256SUMS.asc SHA256SUMS
sha256sum --check --ignore-missing SHA256SUMS
```
EOF
else
  cat <<'EOF'
```bash
sha256sum --check --ignore-missing SHA256SUMS
```
EOF
fi

if [[ -z "$previous" ]]; then
  exit 0
fi
echo
echo "## Changes"
for entry in "${change_groups[@]}"; do
  group="${entry%%|*}"
  [[ -n "${groups[$group]:-}" ]] || continue
  printf '\n### %s\n\n' "${entry#*|}"
  printf '%s' "${groups[$group]}" | LC_ALL=C sort -t $'\t' -k1,1 -k2,2n | cut -f3-
done

if [[ -n "$new_contributors" ]]; then
  printf '\n## New Contributors\n\n%s\n' "$new_contributors"
fi
printf '\n**Full Changelog**: https://github.com/%s/compare/%s...%s\n' "$repo" "$previous" "$tag"
