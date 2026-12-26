#!/usr/bin/env bash
# Releases the version in Cargo.toml once a merge raises it, and keeps the pull request for the
# next patch release (D-32).
# Runs on every push to main, from a checkout with the whole history and its tags.
set -euo pipefail

branch=release/next-patch

withdraw() {
  if [[ -n "$(gh pr list --head "$branch" --state open --json number --jq '.[].number')" ]]; then
    gh pr close "$branch" --delete-branch --comment "$1"
  fi
  echo "No pull request for a patch release: $1"
}

latest=$(git tag --merged HEAD --sort=version:refname | grep -E '^v[0-9]+\.[0-9]+\.[0-9]+$' | tail -n 1)
released=${latest#v}
next=${released%.*}.$((${released##*.} + 1))
current=$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' Cargo.toml)

new_schema=false
git diff --quiet "$latest" HEAD -- crates/store/migrations || new_schema=true

if [[ "$current" != "$released" ]]; then
  withdraw "\`main\` is at $current, on the way to another release."
fi

if [[ "$current" == *-rc.0 ]]; then
  echo "$current only puts main on the way to ${current%-rc.0}, so it is not released."
  exit
fi

if ! git rev-parse --quiet --verify "refs/tags/v$current" > /dev/null; then
  if [[ ! "$current" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-rc\.[0-9]+)?$ ]]; then
    echo "::error::$current is neither X.Y.Z nor X.Y.Z-rc.N, so it is not released."
    exit 1
  fi
  # `~` sorts a release candidate before its release.
  newest=$( (git tag --merged HEAD --list 'v[0-9]*'; echo "v$current") \
    | sed 's/-rc/~rc/' | sort --version-sort | tail -n 1 | sed 's/~rc/-rc/')
  if [[ "$newest" != "v$current" ]]; then
    echo "::error::$current is older than $newest, which main already contains."
    exit 1
  fi
  if "$new_schema" && [[ "${current%%-*}" == "${released%.*}".* ]]; then
    echo "::error::The database schema changed since $latest, so this is at least a minor version."
    exit 1
  fi
  # The merge that raised the version, even when another one has landed on top of it since.
  commit=$(git log -1 --first-parent --format=%H -G"^version = \"$current\"" -- Cargo.toml)
  if [[ "$current" == *-rc.* ]]; then
    gh api "repos/$GITHUB_REPOSITORY/git/refs" --silent \
      -f ref="refs/tags/v$current" -f sha="$commit"
  else
    gh release create "v$current" --target "$commit" --title "v$current" \
      --generate-notes --notes-start-tag "$latest"
  fi
  # A tag made with the workflow's own token starts no workflow, so CD is started on it.
  gh workflow run cd.yml --ref "v$current"
  exit
fi

if [[ "$current" != "$released" ]]; then
  echo "$current is released already."
  exit
fi

if "$new_schema"; then
  withdraw "The database schema changed since $latest, so the next release is at least a minor version."
  exit
fi

# The npm packages are left out: nearly all of them only build, check or test the web UI.
updates=$(git log --no-merges --author='renovate\[bot\]' --format=%s "$latest..HEAD" -- \
  Dockerfile Cargo.toml Cargo.lock)
if [[ -z "$updates" ]]; then
  echo "No update since $latest changes what the image ships."
  exit
fi

git switch --quiet --force-create "$branch"
sed -i "/^\[workspace.package\]/,/^\[/s/^version = .*/version = \"$next\"/" Cargo.toml
cargo update --workspace
git -c user.name='github-actions[bot]' \
  -c user.email='41898282+github-actions[bot]@users.noreply.github.com' \
  commit --quiet --message "chore: set the version to $next" Cargo.toml Cargo.lock
git push --force origin "$branch"

body=$(mktemp)
{
  echo "Merging this releases $next: it tags the merge, creates the GitHub release and publishes the"
  echo "image as \`$next\`, \`${next%.*}\` and \`latest\` (D-32). A host that follows one of the last two"
  echo "restarts on the new image, so mind the recordings."
  echo
  echo "Everything on \`main\` since $latest ships with it, so check that nothing below is unfinished."
  echo "Every merge to \`main\` rebuilds this branch, which drops any commit added to it. CI starts with"
  echo "\"Approve workflows to run\", and CD runs it again before it publishes."
  echo
  gh api "repos/$GITHUB_REPOSITORY/releases/generate-notes" --jq .body \
    -f tag_name="v$next" -f target_commitish="$GITHUB_SHA" -f previous_tag_name="$latest"
} > "$body"

title="chore: release $next"
if [[ -n "$(gh pr list --head "$branch" --state open --json number --jq '.[].number')" ]]; then
  gh pr edit "$branch" --title "$title" --body-file "$body"
else
  gh pr create --base main --head "$branch" --title "$title" --body-file "$body" \
    --assignee "$GITHUB_REPOSITORY_OWNER"
fi
