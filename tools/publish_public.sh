#!/bin/bash
# publish_public.sh <public clone> <message file> [brought in up to]: copy this repository's HEAD into the public
# repository's main as one snapshot commit.
# The public main also takes direct pushes from collaborators. Their commits must be brought into
# this repository first, or the snapshot would wipe them, so this stops when the public main has
# commits that aren't snapshots of ours (committer other than the snapshot address).
# It never force-pushes.
set -e
src=$(cd "$(dirname "$0")/.." && pwd)
pub=$1; msg=$2
[ -d "$pub/.git" ] && [ -f "$msg" ] || { echo "usage: publish_public.sh <public clone> <message file>"; exit 1; }
me=335742381+brayniac6-glitch@users.noreply.github.com
cd "$pub"
git fetch -q origin
git checkout -q main
git reset -q --hard origin/main
# the latest snapshot commit, and anything after it by someone else
last=$(git log --format='%H %ce' origin/main | awk -v me="$me" '$2 == me {print $1; exit}')
# (a third argument: the public commit up to which their work is already brought in)
[ -n "$3" ] && git merge-base --is-ancestor "$last" "$3" && last=$3
others=$(git log --format='%h %ce %an: %s' "$last"..origin/main | awk -v me="$me" '$2 != me')
if [ -n "$others" ]; then
  echo "public main has commits not in our snapshots; bring them in first:"
  echo "$others"
  echo "(diff to bring in: git -C $pub diff $last origin/main)"
  exit 2
fi
git ls-files -z | xargs -0 rm -f
git -C "$src" archive HEAD | tar -x -C "$pub"
git add -A
echo "== $(git diff --cached --shortstat)"
bad=$(git grep --cached -n -i -E 'brayf|gmail|C:\\Users|/c/Users' -- . ':!tools/publish_public.sh' | head -5 || true)
files=$(git ls-files | grep -i -E '^decomp/|\.(dds|mesh|bnk|wem|ogg|mod|exe|dll)$' | head -5 || true)
if [ -n "$bad$files" ]; then
  echo "personal data or game files found; not committed:"; echo "$bad"; echo "$files"
  git reset -q --hard origin/main
  exit 3
fi
git -c user.name=brayniac6-glitch -c user.email="$me" commit -q -F "$msg"
git push -q origin main
git log --oneline -1
