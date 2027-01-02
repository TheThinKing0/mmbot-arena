#!/bin/sh
# Make a MegaMek source tree with the Core Rulebook fixes applied.
#
#   ./make-patched.sh --clone DIR [--ref REF] [--commit] [--build] [--test]
#   ./make-patched.sh MEGAMEK_DIR [--commit] [--build] [--test]
#
#   --clone DIR   clone MegaMek into DIR/megamek (DIR is created and must not exist yet)
#   --ref REF     commit, tag or branch to check out after cloning (default: 48e12d6, the commit the fixes are
#                 cut against; "main" is MegaMek's current development line, which the nightly builds come from)
#   MEGAMEK_DIR   use an existing MegaMek checkout instead (it must have no uncommitted changes)
#   --commit      commit each fix on its own (message: the fix's title); with --clone, on a new branch core-rules
#   --build       compile with Gradle afterwards (gradlew :megamek:jar)
#   --test        run MegaMek's test suite afterwards, the fixes' own tests included (gradlew :megamek:test)
#   --through P  stop after bugs, core, new or buildings (includes preceding parts)
#   --data-ref R  revision of mm-data to clone for Gradle (default: 611d880e2)
#
# The fixes are applied in the order of fixes/series.txt with git apply. The script stops at the first fix that
# does not apply and says which.
# Gradle needs JDK 21 and an mm-data checkout beside the MegaMek one; with --clone it is cloned when needed.
# The same script for PowerShell: make-patched.ps1.

set -u
PIN=48e12d63551581a5b5fb8b5047255dee969745a4
PIN_SHORT=48e12d6
MEGAMEK_URL=https://github.com/MegaMek/megamek.git
MMDATA_URL=https://github.com/MegaMek/mm-data.git
HERE=$(cd "$(dirname "$0")" && pwd)
FIXES="$HERE/fixes"

die() { echo "make-patched: $*" >&2; exit 1; }
usage() { sed -n '2,20p' "$0" | sed 's/^# \{0,1\}//'; exit "${1:-0}"; }

order=series clone= ref=$PIN tree= commit=0 build=0 test=0 data_ref=611d880e2cca14405c64be92f08261b85564150e
while [ $# -gt 0 ]; do
    case "$1" in
        --clone) [ $# -ge 2 ] || die "--clone needs a folder"; clone=$2; shift ;;
        --ref) [ $# -ge 2 ] || die "--ref needs a commit, tag or branch"; ref=$2; shift ;;
        --data-ref) [ $# -ge 2 ] || die "--data-ref needs a revision"; data_ref=$2; shift ;;
        --through) case "${2:-}" in bugs|core|new|buildings) order=$2; shift ;; *) die "invalid --through part" ;; esac ;;
        --commit) commit=1 ;;
        --build) build=1 ;;
        --test) test=1 ;;
        -h|--help) usage 0 ;;
        -*) echo "make-patched: unknown option $1" >&2; usage 2 ;;
        *) [ -z "$tree" ] || die "give one MegaMek folder"; tree=$1 ;;
    esac
    shift
done
[ -n "$clone" ] || [ -n "$tree" ] || usage 2
[ -z "$clone" ] || [ -z "$tree" ] || die "give either --clone DIR or a MegaMek folder, not both"
[ -f "$FIXES/$order.txt" ] || die "no fixes/series.txt beside this script"
command -v git >/dev/null 2>&1 || die "git is not installed"
need_identity() {
    git -C "$1" var GIT_COMMITTER_IDENT >/dev/null 2>&1 ||
        die "--commit needs a git identity (git config --global user.name and user.email)"
}

if [ -n "$clone" ]; then
    [ ! -e "$clone" ] || die "$clone already exists; give a new folder"
    mkdir -p "$clone" || die "cannot create $clone"
    tree="$clone/megamek"
    echo "Cloning MegaMek into $tree ..."
    git clone -q --filter=blob:none --no-checkout "$MEGAMEK_URL" "$tree" || die "git clone failed"
    [ "$commit" = 0 ] || need_identity "$tree"
    git -C "$tree" -c advice.detachedHead=false checkout -q "$ref" || die "cannot check out $ref"
    if [ "$commit" = 1 ]; then git -C "$tree" switch -q -c core-rules || die "cannot create branch core-rules"; fi
fi

[ -d "$tree/megamek/src" ] || die "$tree is not a MegaMek checkout (no megamek/src)"
git -C "$tree" rev-parse --git-dir >/dev/null 2>&1 || die "$tree is not a git checkout"
[ -z "$(git -C "$tree" status --porcelain --untracked-files=no)" ] ||
    die "$tree has uncommitted changes; start from a clean checkout"
[ "$commit" = 0 ] || need_identity "$tree"
at=$(git -C "$tree" rev-parse --short=9 HEAD)
echo "MegaMek at $at ($(git -C "$tree" log -1 --format=%cd --date=short))"

applied=0
index=
[ "$commit" = 0 ] || index=--index   # with --commit, git apply updates the index too
while read -r name; do
    case "$name" in ''|'#'*) continue ;; esac
    patch="$FIXES/$name"
    [ -f "$patch" ] || die "fixes/series.txt names $name, which is not in fixes/"
    if ! out=$(git -C "$tree" apply $index --whitespace=nowarn "$patch" 2>&1); then
        echo "" >&2
        echo "make-patched: fix ${name%.patch} does not apply to MegaMek $at." >&2
        echo "  The $applied fixes before it are applied; nothing of this one is." >&2
        echo "$out" | sed 's/^/  git: /' >&2
        echo "  The fixes are cut against MegaMek $PIN_SHORT; --clone DIR --ref $PIN_SHORT gives a tree they apply to." >&2
        [ ! -f "$HERE/tools/rebase_series.py" ] ||
            echo "  tools/rebase_series.py reports which fixes conflict with a newer MegaMek and why." >&2
        exit 1
    fi
    if [ "$commit" = 1 ]; then
        title=$(head -n 1 "$FIXES/${name%.patch}.md" 2>/dev/null || true)
        [ -n "$title" ] || title=${name%.patch}
        git -C "$tree" -c maintenance.auto=false commit -q -m "$title" -m "Core Rulebook fix ${name%%-*}." ||
            die "commit of ${name%.patch} failed"
    fi
    applied=$((applied + 1))
done < "$FIXES/$order.txt"
echo "Applied $applied fixes."

if [ "$build" = 1 ] || [ "$test" = 1 ]; then
    parent=$(cd "$tree/.." && pwd)
    if [ ! -f "$parent/mm-data/build.gradle.kts" ] && [ ! -f "$parent/mm-data/build.gradle" ]; then
        [ -n "$clone" ] || die "Gradle needs mm-data beside the MegaMek folder: git clone $MMDATA_URL $parent/mm-data"
        echo "Cloning mm-data ($data_ref) into $parent/mm-data ..."
        git clone -q --filter=blob:none --no-checkout "$MMDATA_URL" "$parent/mm-data" || die "mm-data clone failed"
        git -C "$parent/mm-data" -c advice.detachedHead=false checkout -q "$data_ref" || die "cannot check out $data_ref"
    fi
    tasks=
    [ "$build" = 1 ] && tasks=":megamek:jar"
    [ "$test" = 1 ] && tasks="$tasks :megamek:test"
    echo "Running gradlew $tasks ..."
    (cd "$tree" && sh ./gradlew $tasks) || die "Gradle failed (reports under $tree/megamek/build/reports)"
fi

echo "Done: $tree"
echo "To play: cd \"$tree\" && ./gradlew :megamek:run   (keep the game option Rules system at Core Rules)"
