#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Builds ZeroCart for this computer (in a window) and installs it for the current user, under ~/.local. No root: the
# access to the readers, which needs it, is only printed at the end.
set -eu

ROOT=$(cd "$(dirname "$0")/.." && pwd)
CARGO=${CARGO:-cargo}
BIN="$HOME/.local/bin"
SHARE="$HOME/.local/share/zerocart"

(cd "$ROOT" && "$CARGO" build --release -p zerocart-app --features desktop)
install -d "$BIN" "$SHARE/configs" "$HOME/.local/share/applications"
install -m 755 "$ROOT/target/release/zerocart-app" "$BIN/zerocart-desktop"
install -m 644 "$ROOT"/configs/db_*.json "$ROOT"/configs/fc_*.txt "$SHARE/configs/"
install -m 644 "$ROOT/assets/images/zerocart.png" "$SHARE/zerocart.png"
cat > "$HOME/.local/share/applications/zerocart.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=ZeroCart
Comment=Game Boy, GBA and Mega Drive cartridge reader and flasher
Exec=$BIN/zerocart-desktop --db $SHARE/configs
Icon=$SHARE/zerocart.png
StartupWMClass=zerocart
Terminal=false
Categories=Utility;
DESKTOP

echo "Installed: $BIN/zerocart-desktop, and ZeroCart in the application launcher."
# the group of the serial ports: uucp on Arch, dialout on Debian
group=dialout
getent group uucp >/dev/null && group=uucp
id -nG | tr ' ' '\n' | grep -qx "$group" || echo "Serial readers (GBFlash, Chisflash, MD Flasher): sudo usermod -aG $group $USER   then log in again"
if [ ! -e /etc/udev/rules.d/60-zerocart-mddumper.rules ]; then
    echo "MD Dumper: sed 's/GROUP=\"dialout\"/GROUP=\"$group\"/' $ROOT/packaging/60-zerocart-mddumper.rules | sudo tee /etc/udev/rules.d/60-zerocart-mddumper.rules"
    echo "           then: sudo udevadm control --reload-rules, and plug the board in again"
fi
