#!/bin/sh
set -eu

CONCURRENCY="${1:-1}"
LABEL="com.smartautomata.macbuildd"
BASE="$HOME/.local/share/macbuild"
BIN="$HOME/.local/bin/macbuild-remote"
PLIST="$HOME/Library/LaunchAgents/$LABEL.plist"
LOG="$HOME/Library/Logs/macbuildd.log"

mkdir -p "$BASE" "$HOME/.local/bin" "$HOME/Library/LaunchAgents" "$HOME/Library/Logs"
cp "$BASE/macbuild-remote" "$BIN"
chmod +x "$BIN"

cat > "$PLIST" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>$LABEL</string>
  <key>ProgramArguments</key>
  <array>
    <string>/usr/bin/python3</string>
    <string>$BIN</string>
    <string>daemon</string>
  </array>
  <key>WorkingDirectory</key>
  <string>$BASE</string>
  <key>RunAtLoad</key>
  <true/>
  <key>KeepAlive</key>
  <true/>
  <key>ThrottleInterval</key>
  <integer>5</integer>
  <key>ProcessType</key>
  <string>Background</string>
  <key>StandardOutPath</key>
  <string>$LOG</string>
  <key>StandardErrorPath</key>
  <string>$LOG</string>
  <key>EnvironmentVariables</key>
  <dict>
    <key>PATH</key>
    <string>$HOME/.cargo/bin:$HOME/.local/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin</string>
    <key>MACBUILD_CONCURRENCY</key>
    <string>$CONCURRENCY</string>
  </dict>
</dict>
</plist>
PLIST

launchctl bootout "gui/$(id -u)/$LABEL" 2>/dev/null || true
if ! launchctl bootstrap "gui/$(id -u)" "$PLIST" 2>/dev/null; then
  launchctl load -w "$PLIST" 2>/dev/null || true
fi
launchctl kickstart -k "gui/$(id -u)/$LABEL" 2>/dev/null || launchctl start "$LABEL" 2>/dev/null || true

i=0
while [ "$i" -lt 20 ]; do
  if "$BIN" ping 2>/dev/null | grep -q '"ok": true'; then
    echo "macbuildd: up (concurrency=$CONCURRENCY)"
    exit 0
  fi
  i=$((i + 1))
  sleep 1
done

echo "macbuildd: no arrancó; revisa $LOG" >&2
tail -30 "$LOG" 2>/dev/null || true
exit 1
