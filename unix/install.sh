#!/bin/bash
# Installs the game on macOS or Linux. See README.txt, or run: bash install.sh --help
set -eu

fail() { printf '%s\n' "$*" >&2; exit 1; }

kit=$(cd "$(dirname "$0")" && pwd -P)
[ -f "$kit/common.sh" ] || fail "Missing common.sh in $kit. Extract the whole download first."
. "$kit/common.sh"

usage() {
    cat <<TEXT
Usage: bash install.sh [options]

  --game-data PATH       Copy this unpacked MegaMek data folder (images, boards,
                         universe, sounds, mekfiles) instead of downloading it
  --download-game-data   Download the game data without asking
  --install-dir PATH     Install to another folder
  --java-home PATH       Use this Java 21
  --shortcut             Add "$product" to the Desktop (macOS) or to the
                         applications menu (Linux)
  --check-only           Check everything without installing
TEXT
}

game_data= download=0 install_dir= java_home= shortcut=0 check_only=0
while [ $# -gt 0 ]; do
    case $1 in
        --game-data|--install-dir|--java-home)
            [ $# -ge 2 ] || fail "$1 needs a path."
            case $1 in
                --game-data) game_data=$2 ;;
                --install-dir) install_dir=$2 ;;
                --java-home) java_home=$2 ;;
            esac
            shift ;;
        --download-game-data) download=1 ;;
        --shortcut) shortcut=1 ;;
        --check-only) check_only=1 ;;
        -h|--help) usage; exit 0 ;;
        *) usage >&2; fail "Unknown option: $1" ;;
    esac
    shift
done

manifest=$kit/manifest.json
[ -f "$manifest" ] || fail "Missing manifest.json in $kit. Extract the whole download first."

find_platform
if [ -z "$install_dir" ]; then
    case $platform in
        macos-*) install_dir="$HOME/Library/Application Support/$product" ;;
        *) install_dir="${XDG_DATA_HOME:-$HOME/.local/share}/$linux_name" ;;
    esac
fi
case $install_dir in /*) ;; *) install_dir=$PWD/$install_dir ;; esac
case $install_dir in *:*) fail "The install folder's path must not contain a colon: $install_dir" ;; esac

if [ "${platform%%-*}" = macos ] && xattr -p com.apple.quarantine "$kit/bots/$platform/queen" >/dev/null 2>&1; then
    fail "macOS has marked this download as quarantined and would refuse to start the bot
programs, which are not signed by an Apple developer. If you trust the download
and its SHA-256 matches SHA256SUMS-unix.txt, remove the mark and run this again:

  xattr -dr com.apple.quarantine \"$kit\""
fi

find_java
echo "Checking the download ..."
# Every file of the kit is listed as   "path": "sha256"   in manifest.json.
list=$(sed -n 's/^ *"\([^"]*\)": "\([0-9a-f]\{64\}\)",\{0,1\}$/\2  \1/p' "$manifest" | grep -v '  data/' || true)
[ -n "$list" ] || fail "manifest.json lists no files. Extract the complete package again."
(cd "$kit" && printf '%s\n' "$list" | sha256_check) || fail "The download is damaged or incomplete. Extract or download it again."

number() { sed -n "s/^ *\"$1\": \([0-9]*\),\{0,1\}\$/\1/p" "$manifest"; }
commit=$(sed -n 's/^ *"commit": "\([0-9a-f]\{40\}\)",\{0,1\}$/\1/p' "$manifest")
data_mark=$install_dir/game-data-revision.txt
pins=$(sed -n 's/^ *"\(data\/[^"]*\)": "\([0-9a-f]\{64\}\)",\{0,1\}$/\2  \1/p' "$manifest" | sed 's#  data/#  #')
sha256_stdin() {
    local actual
    if command -v sha256sum >/dev/null; then actual=$(sha256sum) || return 1
    else actual=$(shasum -a 256) || return 1
    fi
    [ "${actual%% *}" = "$1" ]
}
matches_revision() {
    [ -n "$pins" ] || return 1
    (
        cd "$1" || exit 1
        cr=$(printf '\r')
        while IFS= read -r pin; do
            printf '%s\n' "$pin" | sha256_check 2>/dev/null && continue
            file=${pin#*  }
            case $file in
                *.board|*.tileset|*.txt|*.mtf|*.xml)
                    # A checkout may represent the same text with CRLF.
                    [ -f "$file" ] &&
                    (sed "s/$cr\$//" "$file" | sha256_stdin "${pin%% *}") || exit 1 ;;
                *) exit 1 ;;
            esac
        done <<< "$pins"
    )
}
replace_data=0
data_message="Game data not found."
if [ -L "$install_dir/data" ]; then
    replace_data=1
    data_message="The game data folder is a link. This installer needs its own copy. The linked folder will stay unchanged."
elif [ -e "$install_dir/data" ]; then
    [ -d "$install_dir/data" ] || fail "A file is in the way at $install_dir/data. Rename it or choose another --install-dir."
    if [ -f "$data_mark" ] && [ "$(cat "$data_mark")" != "$commit" ]; then
        replace_data=1
        data_message="The installed game data belongs to an earlier version. This version needs newer game data."
    elif ! is_game_data "$install_dir/data" || ! matches_revision "$install_dir/data"; then
        replace_data=1
        data_message="The installed game data is incomplete or has changed. This version needs a fresh copy."
    fi
fi
[ ! -d "$data_mark" ] || fail "A folder is in the way at $data_mark. Rename it or choose another --install-dir."
if [ -n "$game_data" ]; then
    [ -d "$game_data" ] || fail "No such folder: $game_data. Check --game-data or use --download-game-data."
    game_data=$(cd "$game_data" && pwd -P)
    is_game_data "$game_data" || fail "Not an unpacked MegaMek data folder: $game_data. Choose the data folder itself or use --download-game-data."
    matches_revision "$game_data" || fail "The game data does not match this version. Choose the matching folder with --game-data PATH or use --download-game-data."
elif [ "$replace_data" = 0 ] && is_game_data "$install_dir/data"; then
    game_data=$install_dir/data
fi

data_files=$(number files) data_bytes=$(number bytes)
data_url="https://github.com/MegaMek/mm-data/archive/$commit.tar.gz"
data_size="about $(number download_mb) MB to download, $((data_bytes / 1048576)) MB unpacked"

for bot in queen council; do
    program=$kit/bots/$platform/$bot
    [ -x "$program" ] || chmod +x "$program"
    identity=$("$program" --identity) ||
        fail "The bot program $bot does not start on this computer. Check the system requirements in README.txt."
    echo "  $identity starts"
done

work=
# Leave interrupted data copies intact, including any previous-data backup.
trap 'exit 1' INT TERM

swap_data() {
    local previous="$install_dir/data-previous-${work##*-}"
    if [ "$replace_data" = 1 ]; then
        [ ! -e "$previous" ] && [ ! -L "$previous" ] || fail "Backup name already in use at $previous. Run the installer again."
        mv "$install_dir/data" "$previous"
    fi
    if ! mv "$1" "$install_dir/data"; then
        if [ "$replace_data" = 1 ]; then mv "$previous" "$install_dir/data"; fi
        fail "Could not install the new game data. Check permissions on $install_dir and try again."
    fi
    if [ "$replace_data" = 1 ]; then
        if [ -L "$previous" ]; then
            echo "Your old link is now at $previous. The folder it points to is unchanged."
        else
            echo "Your previous game data is in $previous"
            echo "Any units and maps you added are in that folder. Copy out what you want to keep, then you can delete it."
        fi
    fi
}

get_game_data() {
    local base=$install_dir
    if [ "$check_only" = 1 ]; then base=${TMPDIR:-/tmp}; fi
    command -v curl >/dev/null || fail "curl is needed to download the game data. Install it, or pass --game-data PATH."
    free=$(df -Pk "$base" | awk 'NR == 2 { print $4 }')
    [ "$free" -ge $((data_bytes / 1024 * 2)) ] || fail "Not enough free space for the game data ($data_size). Free some space and run this again."
    work=$(mktemp -d "$base/get-XXXXXX")
    # This directory contains only the download. Previous data always stays outside it.
    trap 'rm -rf "$work"' EXIT
    try=1
    # GitHub cannot continue a broken download of this file, so each try starts again.
    until curl --fail --location --proto '=https' --proto-redir '=https' --connect-timeout 30 \
        --speed-limit 1000 --speed-time 60 --output "$work/mm-data.tar.gz" "$data_url"; do
        [ $try -lt 3 ] || fail "The game data could not be downloaded. Try again later, or pass --game-data PATH."
        try=$((try + 1))
        echo "The download stopped. Trying again."
    done
    echo "Unpacking the game data ..."
    tar -xzf "$work/mm-data.tar.gz" -C "$work" "mm-data-$commit/data" || fail "The game data could not be unpacked. Try again or pass --game-data PATH."
    new=$work/mm-data-$commit/data
    count=$(find "$new" -type f | wc -l | tr -d ' ')
    bytes=$(find "$new" -type f -exec cat {} + | wc -c | tr -d ' ')
    [ "$count" = "$data_files" ] && [ "$bytes" = "$data_bytes" ] ||
        fail "The game data is incomplete: $count files with $bytes bytes, expected $data_files with $data_bytes. Try again or pass --game-data PATH."
    matches_revision "$new" ||
        fail "The game data does not match this version. Choose the matching folder with --game-data PATH or use --download-game-data."
    is_game_data "$new" || fail "The game data is incomplete. Try again or pass --game-data PATH."
    if [ "$check_only" = 0 ]; then swap_data "$new"; fi
    rm -rf "$work"
    trap - EXIT
    work=
}

if [ $check_only = 1 ]; then
    if [ -z "$game_data" ] && [ "$download" = 1 ]; then
        get_game_data
    elif [ -z "$game_data" ]; then
        fail "$data_message Run without --check-only to download it ($data_size), or pass --game-data PATH."
    fi
    echo "CHECK-OK platform=$platform java=$java install_dir=$install_dir"
    exit 0
fi

if [ -z "$game_data" ]; then
    echo "$data_message It can be downloaded from MegaMek's public repository:"
    echo "  $data_url"
    echo "  $data_size"
    if [ $download = 0 ]; then
        printf 'Download it now? (Y/N) '
        read -r answer || answer=n
        case $answer in
            y|Y|yes|Yes|YES) ;;
            *) echo "Nothing was installed. To use a data folder you have, add --game-data PATH."; exit 1 ;;
        esac
    fi
    mkdir -p "$install_dir"
    get_game_data
    game_data=$install_dir/data
fi

echo "Installing into $install_dir ..."
mkdir -p "$install_dir/bots" "$install_dir/lib" "$install_dir/licenses" "$install_dir/home"
cp "$kit"/licenses/* "$install_dir/licenses/"
[ -d "$install_dir/mmconf" ] || cp -R "$kit/Runtime/mmconf" "$install_dir/mmconf"
# Recover missing startup files after an interrupted copy. Keep local settings and links intact.
for asset in skins/defaultSkin.xml milestoneReleases.yml; do
    config=$install_dir/mmconf/$asset
    if [ ! -e "$config" ] && [ ! -L "$config" ] && [ ! -L "$install_dir/mmconf" ] &&
       [ ! -L "$(dirname "$config")" ] && [ -f "$kit/Runtime/mmconf/$asset" ]; then
        mkdir -p "$(dirname "$config")"
        cp -n "$kit/Runtime/mmconf/$asset" "$config"
    fi
done
if [ "$game_data" != "$install_dir/data" ]; then
    if [ -e "$install_dir/data" ] && [ "$replace_data" = 0 ]; then
        echo "Keeping the game data already in $install_dir/data."
    else
        echo "Copying the game data ..."
        work=$(mktemp -d "$install_dir/get-XXXXXX")
        cp -RL "$game_data" "$work/data"
        is_game_data "$work/data" || fail "The game data is incomplete. Try again or pass --game-data PATH."
        matches_revision "$work/data" || fail "The game data does not match this version. Choose the matching folder with --game-data PATH or use --download-game-data."
        swap_data "$work/data"
        rmdir "$work"
        work=
    fi
fi
mark_tmp=$(mktemp "$install_dir/.data-revision-XXXXXX")
printf '%s\n' "$commit" > "$mark_tmp"
mv -f "$mark_tmp" "$data_mark"
# MegaMek reads again only the unit files newer than its list of units, so after an update it would keep the values that
# the old version worked out. Without the list it makes a new one at the next start.
# One that came with --game-data goes too: it names the files of the folder it was made in, and every unit would be there twice.
cache=$install_dir/data/mekfiles/units.cache
if [ -f "$cache" ] && [ ! -L "$cache" ] && [ ! -L "$install_dir/data/mekfiles" ]; then rm -f "$cache"; fi
# Stage on the installation volume. Hard links keep the previous inodes until the new launcher passes.
stage=$(mktemp -d "$install_dir/.update-XXXXXX")
mkdir -p "$stage/lib" "$stage/bots" "$stage/old/lib" "$stage/old/bots"
for name in "$file_name-Bots.jar" play.sh common.sh README.txt LICENSE-GPLv3.txt THIRD-PARTY-NOTICES.txt LIBRARIES.md BOT_SUPPORT.md; do
    cp "$kit/$name" "$stage/$name"
done
cp "$kit"/lib/*.jar "$stage/lib/"
for bot in queen council; do
    # A new file, not a new content: macOS remembers the signature of a program that has run.

    cp "$kit/bots/$platform/$bot" "$stage/bots/$bot"
done
chmod 755 "$stage/play.sh" "$stage"/bots/queen "$stage"/bots/council
printf '%s\n' "$list" | grep -E "  ($file_name-Bots\.jar|lib/.*|bots/$platform/.*)\$" |
    sed "s#  bots/$platform/#  bots/#" > "$stage/installed.sha256"
# For later versions: every file of this version. Those of mmconf are the defaults it came with; an mmconf that was
# already here is kept as it was.
printf '%s\n' "$list" | grep -v '  install\.sh$' |
    sed -e "s#  bots/$platform/#  bots/#" -e '/  bots\/.*\//d' -e 's#  Runtime/#  #' > "$stage/installed-files.sha256"
printf '%s\n' "$java" > "$stage/java.txt"

(cd "$stage" && sha256_check < installed.sha256) || fail "The download is damaged or incomplete. Extract or download it again."
files=()
rollback() {
    result=$?
    trap - EXIT INT TERM
    # Bash 3.2 treats an empty array as unset under set -u.
    for file in ${files[@]+"${files[@]}"}; do
        if [ -f "$stage/old/$file" ]; then
            mv -f "$stage/old/$file" "$install_dir/$file"
        elif [ ! -f "$stage/$file" ]; then
            rm -f "$install_dir/$file"
        fi
    done
    exit "$result"
}
trap rollback EXIT
for path in "$stage"/*.jar "$stage"/lib/*.jar "$stage"/bots/* "$stage"/*.sh "$stage"/*.txt "$stage"/*.md "$stage"/installed-files.sha256 "$stage"/installed.sha256; do
    file=${path#"$stage"/}
    live=$install_dir/$file
    if [ -L "$live" ] || [ -d "$live" ]; then fail "A link or directory is in the way at $live. Rename it and try again."; fi
    if [ -f "$live" ]; then
        ln "$live" "$stage/old/$file" 2>/dev/null || cp -p "$live" "$stage/old/$file"
    fi
    files+=("$file")
    mv -f "$path" "$live"
done
bash "$install_dir/play.sh" --check-only
trap - EXIT
if [ -f "$stage/old/installed.sha256" ]; then
    previous=$stage/old/installed.sha256
else
    previous=/dev/null
fi

# Remove the libraries that the version installed here before had listed in installed.sha256 and this one does not have.
# A file that is not in that list, or was changed since, stays. Names are compared without case, as macOS does.
if [ -f "$previous" ] && [ ! -L "$install_dir/lib" ]; then
    sed -n 's#^\([0-9a-f]\{64\}\)  lib/\([^/]*\.jar\)$#\1 \2#p' "$previous" |
        while read -r sha name; do
            file=$install_dir/lib/$name
            if printf '%s\n' "$list" | grep -iqF "  lib/$name" || [ ! -f "$file" ] || [ -L "$file" ]; then continue; fi
            if (cd "$install_dir" && printf '%s  lib/%s\n' "$sha" "$name" | sha256_check 2>/dev/null); then rm -f "$file"; fi
        done
fi
for file in ${files[@]+"${files[@]}"}; do rm -f "$stage/old/$file"; done
rmdir "$stage/old/lib" "$stage/old/bots" "$stage/old" "$stage/lib" "$stage/bots" "$stage"
if [ $shortcut = 1 ]; then
    case $platform in
        macos-*)
            target="$HOME/Desktop/$product.command"
            printf '#!/bin/bash\nexec bash %q "$@"\n' "$install_dir/play.sh" > "$target"
            chmod 755 "$target" ;;
        *)
            target="${XDG_DATA_HOME:-$HOME/.local/share}/applications/$linux_name.desktop"
            case $install_dir in *[\"\\\`\$%]*) fail "Installed, but no shortcut: the folder's path has special characters. Start the game with $install_dir/play.sh." ;; esac
            mkdir -p "$(dirname "$target")"
            printf '[Desktop Entry]\nType=Application\nName=%s\nExec="%s"\nCategories=Game;\n' "$product" "$install_dir/play.sh" > "$target" ;;
    esac
    echo "Created $target"
fi

echo
echo "Installed. To play:"
echo "  \"$install_dir/play.sh\""
