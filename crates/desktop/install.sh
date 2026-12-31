#!/bin/sh
# Adds LumenView to the application menu of this user. Run it again after a
# new build. `install.sh --remove` takes it out again.
set -eu
cd "$(dirname "$0")/../.."
project=$(pwd)
# In a further working copy, .env and connection.conf are in the main one.
if common=$(git rev-parse --path-format=absolute --git-common-dir 2>/dev/null); then project=$(dirname "$common"); fi
data=${XDG_DATA_HOME:-$HOME/.local/share}
program=$HOME/.local/bin/lumenview-desktop
icon=$data/icons/hicolor/512x512/apps/lumenview-desktop.png
entry=$data/applications/lumenview-desktop.desktop

# The program was called TradingUI before.
remove_old() {
    rm -f "$HOME/.local/bin/tradingui-desktop" "$data/icons/hicolor/512x512/apps/tradingui-desktop.png" \
        "$data/applications/tradingui-desktop.desktop"
}

if [ "${1:-}" = --remove ]; then
    rm -f "$program" "$icon" "$entry"
    remove_old
    echo "LumenView is removed from the application menu. Settings are kept."
    exit
fi
if [ ! -f target/release/lumenview-desktop ]; then
    echo "First build it: cargo build --release -p lumenview-desktop" >&2
    exit 1
fi
install -Dm755 target/release/lumenview-desktop "$program"
install -Dm644 crates/desktop/icons/icon.png "$icon"
mkdir -p "$(dirname "$entry")"
# Path is the folder where the program looks for .env and connection.conf.
cat > "$entry" <<EOF
[Desktop Entry]
Type=Application
Name=LumenView
Comment=Live charts directly from the MT5 broker
Exec="$program"
Path=$project
Icon=lumenview-desktop
Categories=Office;Finance;
StartupWMClass=lumenview-desktop
EOF
remove_old
echo "LumenView is in the application menu now."
