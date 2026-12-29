#!/bin/bash
# Starts the game. Options: --no-game-log, --check-only, --java-home PATH, --crash-report FILE
# --crash-report: If the launcher stops unexpectedly, save a local report with the kit version and exit status.
set -eu

fail() { printf '%s\n' "$*" >&2; exit 1; }

here=$(cd "$(dirname "$0")" && pwd -P)
. "$here/common.sh"

game_log=1 check_only=0 java_home=
crash_report=
while [ $# -gt 0 ]; do
    case $1 in
        --no-game-log|-NoGameLog) game_log=0 ;;
        --check-only) check_only=1 ;;
        --crash-report) [ $# -ge 2 ] || fail "$1 needs a path."; crash_report=$2; shift ;;
        --java-home) [ $# -ge 2 ] || fail "$1 needs a path."; java_home=$2; shift ;;
        *) fail "Unknown option: $1. Options: --no-game-log, --check-only, --java-home PATH, --crash-report FILE" ;;
    esac
    shift
done

case $crash_report in '' | /*) ;; *) crash_report=$PWD/$crash_report ;; esac
if [ -n "$java_home" ]; then java_home=$(cd "$java_home" && pwd -P); fi
cd "$here"
[ -f installed.sha256 ] || fail "Run install.sh first."
find_platform
java=$(cat java.txt 2>/dev/null || true)
if [ -n "$java_home" ] || ! is_java21 "$java"; then find_java; fi
sha256_check < installed.sha256 || fail "A file of $product is damaged. Install it again."
for item in mmconf/skins/defaultSkin.xml mmconf/milestoneReleases.yml data/images/hexes/defaulthexset.txt \
    data/images/hexes/atmospheric.tileset data/universe/eras.xml data/sounds/call.wav; do
    [ -f "$item" ] || fail "Missing file: $here/$item"
done
for item in data/boards data/universe/factions data/mekfiles/meks; do
    [ -d "$item" ] || fail "Missing folder: $here/$item"
done
is_game_data "$here/data" || fail "Missing folder: $here/data/mekfiles/meks"
# Without savegames MegaMek skips the first round's automatic save.
mkdir -p home savegames

classpath=$here/$file_name-Bots.jar
while read -r _ file; do
    case $file in lib/*) classpath=$classpath:$here/$file ;; esac
done < installed.sha256

set -- -Xmx4096m \
    --add-opens java.base/java.util=ALL-UNNAMED \
    --add-opens java.base/java.util.concurrent=ALL-UNNAMED \
    -Dsun.awt.disablegrab=true \
    -XX:-UseBASE64Intrinsics \
    -Dsentry.enabled=false \
    -Dsentry.dsn= \
    "-Duser.home=$here/home" \
    "-Dmegamek.bots.dir=$here/bots" \
    "-Dmegamek.data.dir=$here/data" \
    "-Dmegamek.gamelog.home=$here"
case $platform in macos-*) set -- "$@" "-Xdock:name=$product" ;; esac
if [ $game_log = 1 ]; then set -- "$@" -Dmegamek.gamelog.enabled=true; fi
set -- "$@" -cp "$classpath" megamek.client.bot.princess.UnifiedLobbyMain

# Java and bot settings in the environment must not change the game.
unset JAVA_TOOL_OPTIONS _JAVA_OPTIONS JDK_JAVA_OPTIONS CLASSPATH SENTRY_DSN
for name in $(env | sed -n 's/^\(BOT_[A-Za-z0-9_]*\)=.*/\1/p'); do unset "$name"; done

if [ $check_only = 1 ]; then
    out=$("$java" "$@" --check-only 2>&1) || fail "$product does not start: $out"
    case $out in *DATA-READY*) ;; *) fail "$product did not find its game data: $out" ;; esac
    echo "CHECK-OK bots=2 game_log=$game_log java=$java"
    exit 0
fi
if [ -z "$crash_report" ]; then exec "$java" "$@"; fi
result=0
"$java" "$@" || result=$?
if [ "$result" -ne 0 ]; then
    (set -C; printf 'version=%s\nexitCode=%s\n' '@VERSION@' "$result" > "$crash_report") || true
fi
exit "$result"
