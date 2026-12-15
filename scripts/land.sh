#!/bin/zsh
# Lands a finished branch on main: runs the gate in the branch's worktree, publishes a merge
# commit whose tree is exactly the tested commit, then removes the worktree and the branch.
# Usage: ./scripts/land.sh <branch>
# Without an `origin` remote it lands on the local main only (nothing is pushed).
# Refuses (changing nothing) when the worktree has uncommitted changes, the branch does not
# contain the newest main, the gate fails or the branch moved during the gate.
# Cleanup never discards work: a worktree holding files git ignores, a branch that gained a
# commit, and a remote branch with commits that were not landed are all kept and reported.
set -euo pipefail
cd "$(dirname "$0")/.."

BASE=main
REMOTE=origin
# Ignored files that removing a worktree may delete without asking.
DISPOSABLE_IGNORED='^!! (target/|build/|\.build/|\.DS_Store)$'

fail() {
  echo "land: $*" >&2
  exit 1
}

[[ $# -eq 1 ]] || fail "usage: ./scripts/land.sh <branch>"
branch=$1
[[ $branch != "$BASE" ]] || fail "$BASE is where branches land, not a branch to land"

main_checkout=$(cd "$(git rev-parse --git-common-dir)/.." && pwd -P)
worktree=$(git worktree list --porcelain | awk -v ref="refs/heads/$branch" '
  /^worktree / { path = substr($0, 10) }
  $1 == "branch" && $2 == ref { print path; exit }')
[[ -n $worktree ]] || fail "no worktree has '$branch' checked out"
worktree=$(cd "$worktree" && pwd -P)
[[ $worktree != "$main_checkout" ]] || fail "'$branch' is in the main checkout; work in a worktree"
[[ -z $(git -C "$worktree" status --porcelain) ]] || fail "uncommitted changes in $worktree"

has_remote=false
if git remote get-url "$REMOTE" >/dev/null 2>&1; then
  has_remote=true
  git fetch -q "$REMOTE" "$BASE"
  base_ref="$REMOTE/$BASE"
else
  base_ref="$BASE"
fi
base_tip=$(git rev-parse "$base_ref")
tested=$(git -C "$worktree" rev-parse HEAD)
[[ $tested != "$base_tip" ]] || fail "'$branch' has nothing to land"
# Only then is the merged tree identical to the tree the gate ran on.
git merge-base --is-ancestor "$base_tip" "$tested" \
  || fail "'$branch' does not contain the newest $BASE; merge $base_ref into it and retry"

(cd "$worktree" && ./scripts/check.sh) || fail "the gate failed; nothing was landed"
[[ $(git -C "$worktree" rev-parse HEAD) == "$tested" ]] || fail "'$branch' moved during the gate"
[[ -z $(git -C "$worktree" status --porcelain) ]] || fail "the gate left changes in $worktree"

# Built without a checkout, so a refused push leaves every working tree as it was.
merge=$(git commit-tree "$tested^{tree}" -p "$base_tip" -p "$tested" -m "Merge $branch into $BASE")
if $has_remote; then
  git push -q "$REMOTE" "${merge}:refs/heads/$BASE" \
    || fail "the push was refused ($BASE moved or is protected); nothing was landed"
else
  git update-ref "refs/heads/$BASE" "$merge" "$base_tip" || fail "$BASE moved; nothing was landed"
fi
echo "landed $branch on $BASE as ${merge:0:7}"

# From here the change is on main: cleanup reports what it leaves behind and never fails.
cd "$main_checkout"
if $has_remote; then
  git fetch -q "$REMOTE" "$BASE" || true
  if [[ $(git branch --show-current) != "$BASE" || -n $(git status --porcelain) ]] \
    || ! git merge -q --ff-only "$REMOTE/$BASE" 2>/dev/null; then
    echo "note: the main checkout could not follow $REMOTE/$BASE; pull it by hand"
  fi
elif [[ $(git branch --show-current) == "$BASE" && -z $(git status --porcelain) ]]; then
  # update-ref moved main under the checkout; bring its files up to the landed tree.
  git reset -q --hard "$merge"
else
  echo "note: the main checkout is not a clean $BASE; check it out by hand"
fi

leftovers=$(git -C "$worktree" status --porcelain --ignored | grep -v -E "$DISPOSABLE_IGNORED" || true)
if [[ -n $leftovers ]]; then
  echo "note: kept $worktree and '$branch': the worktree holds files that are not on $BASE:
$leftovers"
elif ! git worktree remove "$worktree" 2>/dev/null; then
  echo "note: could not remove $worktree (locked or in use); remove it and '$branch' by hand"
# Deletes the branch only while it still points at the landed commit.
elif ! git update-ref -d "refs/heads/$branch" "$tested" 2>/dev/null; then
  echo "note: kept '$branch': it gained commits that were not landed"
fi

$has_remote || exit 0
remote_tip=$(git ls-remote "$REMOTE" "refs/heads/$branch" | cut -f1)
if [[ -n $remote_tip ]]; then
  if git merge-base --is-ancestor "$remote_tip" "$tested" 2>/dev/null; then
    git push -q "$REMOTE" --force-with-lease="refs/heads/$branch:$remote_tip" ":refs/heads/$branch" \
      || echo "note: could not delete $REMOTE/$branch; it changed during cleanup"
  else
    echo "note: kept $REMOTE/$branch: it has commits that were not landed"
  fi
fi
