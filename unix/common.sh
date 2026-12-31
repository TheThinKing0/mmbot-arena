# Shared by install.sh and play.sh. stage_unix.py fills in the names.
product='@PRODUCT@'
file_name='@FILE_NAME@'
linux_name='@LINUX_NAME@'

find_platform() {
    case "$(uname -s) $(uname -m)" in
        "Darwin arm64") platform=macos-arm64 ;;
        "Darwin x86_64")
            platform=macos-x86_64
            # A terminal running under Rosetta reports the wrong processor.
            if [ "$(sysctl -n sysctl.proc_translated 2>/dev/null || true)" = 1 ]; then platform=macos-arm64; fi ;;
        "Linux x86_64") platform=linux-x86_64 ;;
        *) fail "$product has no bot programs for this computer: $(uname -s) $(uname -m)." ;;
    esac
}

sha256_check() {
    if command -v sha256sum >/dev/null; then sha256sum -c - >/dev/null; else shasum -a 256 -c - >/dev/null; fi
}

is_game_data() {
    [ -f "$1/images/hexes/defaulthexset.txt" ] && [ -f "$1/images/hexes/atmospheric.tileset" ] &&
        [ -f "$1/universe/eras.xml" ] && [ -f "$1/sounds/call.wav" ] &&
        [ -d "$1/boards" ] && [ -d "$1/universe/factions" ] &&
        [ -n "$(find "$1/universe/factions" -type f 2>/dev/null | head -n 1)" ] &&
        [ -n "$(find -L "$1/mekfiles/meks" -name '*.mtf' -type f 2>/dev/null | head -n 1)" ]
}

# 64-bit Java 21 with a desktop.
is_java21() {
    [ -x "$1" ] || return 1
    java_info=$(env -u JAVA_TOOL_OPTIONS -u _JAVA_OPTIONS -u JDK_JAVA_OPTIONS "$1" -XshowSettings:properties -version 2>&1) || return 1
    printf '%s\n' "$java_info" | grep -q '^ *java\.specification\.version = 21 *$' || return 1
    printf '%s\n' "$java_info" | grep -q '^ *sun\.arch\.data\.model = 64 *$' || return 1
    "$1" --list-modules 2>/dev/null | grep -q '^java\.desktop@21' || return 1
    if [ "$platform" = linux-x86_64 ]; then
        java_dir=$(printf '%s\n' "$java_info" | sed -n 's/^ *java\.home = //p')
        [ -f "$java_dir/lib/libawt_xawt.so" ] || { headless=$1; return 1; }
    fi
}

# Sets java. Uses $java_home if it is not empty.
find_java() {
    headless=
    if [ -n "$java_home" ]; then
        java=$(cd "$java_home" && pwd -P)/bin/java
        is_java21 "$java" || fail "Not a 64-bit Java 21 with a desktop: $java_home"
        return
    fi
    for java in "${JAVA_HOME:-/none}/bin/java" \
        "$(/usr/libexec/java_home -v 21 2>/dev/null || echo /none)/bin/java" \
        /Library/Java/JavaVirtualMachines/*21*/Contents/Home/bin/java \
        "$HOME"/Library/Java/JavaVirtualMachines/*21*/Contents/Home/bin/java \
        /opt/homebrew/opt/openjdk@21/bin/java /usr/local/opt/openjdk@21/bin/java \
        /usr/lib/jvm/*21*/bin/java /opt/java/*21*/bin/java /opt/*jdk*21*/bin/java \
        "$HOME"/.sdkman/candidates/java/21*/bin/java \
        "$([ "${platform%%-*}" = macos ] || command -v java || true)"; do
        if is_java21 "$java"; then java=$(cd "$(dirname "$java")" && pwd -P)/java; return; fi
    done
    [ -z "$headless" ] || fail "The Java 21 found here has no desktop part: $headless
Install the full one, for example: sudo apt install openjdk-21-jre"
    case $platform in
        macos-arm64) where="Get the macOS aarch64 .pkg (JRE) from https://adoptium.net/temurin/releases/?version=21" ;;
        macos-x86_64) where="Get the macOS x64 .pkg (JRE) from https://adoptium.net/temurin/releases/?version=21" ;;
        *) where="Install it with your package manager, for example
  Debian, Ubuntu:  sudo apt install openjdk-21-jre
  Fedora:          sudo dnf install java-21-openjdk
or from https://adoptium.net/temurin/releases/?version=21" ;;
    esac
    fail "$product needs 64-bit Java 21, which was not found.
$where
and run this again. If you have it in another folder, add --java-home PATH."
}
