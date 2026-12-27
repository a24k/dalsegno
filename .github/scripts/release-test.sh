#!/usr/bin/env bash
# Runs release.sh on small repositories made for each case, with stand-ins for `gh` and `cargo`,
# and compares its exit status and the changes it asks of GitHub with the expected ones.
set -euo pipefail

script=$(cd "$(dirname "$0")" && pwd)/release.sh
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
export GIT_AUTHOR_NAME=test GIT_AUTHOR_EMAIL=test@example.com
export GIT_COMMITTER_NAME=test GIT_COMMITTER_EMAIL=test@example.com
export GITHUB_REPOSITORY=owner/repo GITHUB_REPOSITORY_OWNER=owner GITHUB_SHA=head
export CALLS="$work/calls" OPEN_PR=

mkdir "$work/bin"
cat > "$work/bin/gh" <<'STUB'
#!/usr/bin/env bash
case "$1 $2" in
  "pr list") echo "$OPEN_PR" ;;
  *generate-notes*) echo notes ;;
  *) echo "$*" | sed 's/--body-file [^ ]*/--body-file BODY/' >> "$CALLS" ;;
esac
STUB
printf '#!/usr/bin/env bash\n' > "$work/bin/cargo"
chmod +x "$work/bin/gh" "$work/bin/cargo"
export PATH="$work/bin:$PATH"

set_version() {
  printf '[workspace.package]\nversion = "%s"\n\n[workspace.dependencies]\nserde = "1"\n' "$1" \
    > Cargo.toml
}

# Merges what is in the working tree, as a pull request does.
merge() {
  git switch --quiet --create topic
  git add --all
  git commit --quiet --message "$1"
  git switch --quiet main
  git merge --quiet --no-ff --message "Merge $1" topic
  git branch --quiet --delete topic
}

raise() {
  set_version "$1"
  merge "version $1"
  raised=$(git rev-parse HEAD)
}

release() {
  raise "$1"
  git tag "v$1"
}

add_migration() {
  echo "select 1;" > crates/store/migrations/2.sql
}

# A repository whose last release is 0.6.3.
new_repo() {
  name=$1
  repo="$work/$((cases += 1))"
  OPEN_PR=
  : > "$CALLS"
  git init --quiet --bare "$repo.git"
  git init --quiet --initial-branch main "$repo"
  cd "$repo"
  git remote add origin "$repo.git"
  mkdir -p crates/store/migrations
  echo "select 1;" > crates/store/migrations/1.sql
  echo "FROM scratch" > Dockerfile
  touch Cargo.lock
  set_version 0.6.0-rc.1
  git add --all
  git commit --quiet --message start
  git tag v0.6.0-rc.1
  release 0.6.0
  release 0.6.3
}

# The expected exit status, then each expected call to `gh` that changes something.
expect() {
  local status=0 expected=$1
  shift
  "$script" > "$work/output" 2>&1 || status=$?
  if [[ "$status" == "$expected" ]] && diff <(printf '%s' "${@/%/$'\n'}") "$CALLS" > "$work/diff"
  then
    echo "ok: $name"
  else
    echo "FAILED: $name (exit status $status, expected $expected)"
    cat "$work/diff" "$work/output"
    failures=$((failures + 1))
  fi
}

tags_candidate() {
  expect 0 "api repos/owner/repo/git/refs --silent -f ref=refs/tags/v$1 -f sha=$raised" \
    "workflow run cd.yml --ref v$1"
}

creates_release() {
  expect 0 "release create v$1 --target $raised --title v$1 --generate-notes --notes-start-tag v0.6.3" \
    "workflow run cd.yml --ref v$1"
}

cases=0
failures=0

new_repo "a version that is tagged already is left alone"
release 0.7.0-rc.1
expect 0

new_repo "a candidate is tagged"
raise 0.7.0-rc.1
tags_candidate 0.7.0-rc.1

new_repo "the tag goes on the merge that raised the version, not on a later one"
release 0.7.0-rc.1
raise 0.7.0-rc.2
echo later > README.md
merge later
tags_candidate 0.7.0-rc.2

new_repo "candidate 10 is newer than candidate 9"
release 0.7.0-rc.9
raise 0.7.0-rc.10
tags_candidate 0.7.0-rc.10

new_repo "a candidate for a new minor version may change the schema"
add_migration
raise 0.7.0-rc.1
tags_candidate 0.7.0-rc.1

new_repo "an open pull request for a patch is closed once main moves to another version"
raise 0.7.0-rc.1
OPEN_PR=9
expect 0 \
  "pr close release/next-patch --delete-branch --comment \`main\` is at 0.7.0-rc.1, on the way to another release." \
  "api repos/owner/repo/git/refs --silent -f ref=refs/tags/v0.7.0-rc.1 -f sha=$raised" \
  "workflow run cd.yml --ref v0.7.0-rc.1"

new_repo "candidate 0 is not released"
raise 0.7.0-rc.0
expect 0

new_repo "a release follows its candidate, with the notes since the last release"
release 0.7.0-rc.1
raise 0.7.0
creates_release 0.7.0

new_repo "a release of a new minor version may change the schema"
add_migration
raise 0.7.0
creates_release 0.7.0

new_repo "a patch is released"
raise 0.6.4
creates_release 0.6.4

new_repo "a patch that changes the schema is refused"
add_migration
raise 0.6.4
expect 1

new_repo "a version older than one main contains is refused"
release 0.7.0-rc.1
raise 0.6.4
expect 1

new_repo "a version of another form is refused"
raise 0.7.0-beta.1
expect 1

new_repo "a merge that changes nothing in the image offers no patch"
echo later > README.md
merge later
expect 0

renovate() {
  echo "# updated" >> Dockerfile
  GIT_AUTHOR_NAME='renovate[bot]' merge "chore: update"
}

new_repo "a Renovate update of the image opens the pull request for a patch"
renovate
expect 0 \
  "pr create --base main --head release/next-patch --title chore: release 0.6.4 --body-file BODY --assignee owner"

name="the branch of that pull request raises the version"
if [[ "$(git --git-dir "$repo.git" show release/next-patch:Cargo.toml)" == *'version = "0.6.4"'* ]]; then
  echo "ok: $name"
else
  echo "FAILED: $name"
  failures=$((failures + 1))
fi

new_repo "a second update edits the pull request that is open"
renovate
OPEN_PR=9
expect 0 "pr edit release/next-patch --title chore: release 0.6.4 --body-file BODY"

new_repo "a new schema closes the pull request for a patch"
renovate
add_migration
merge migration
OPEN_PR=9
expect 0 \
  "pr close release/next-patch --delete-branch --comment The database schema changed since v0.6.3, so the next release is at least a minor version."

if ((failures > 0)); then
  echo "$failures failed"
  exit 1
fi
