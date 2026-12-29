#!/usr/bin/env bash
# Installs the package in dist-desktop/ on this Windows or Mac machine and opens it with a share that
# is already set up, so that the share can be downloaded from elsewhere at #<code>. For a throwaway
# machine: it installs the app and leaves it there.
#   scripts/try-desktop.sh <ten-character code> <seconds to stay open>
set -euo pipefail
cd "$(dirname "$0")/.."
code=$1 seconds=$2
mkdir -p dist-desktop/try
export TAILSEND_DATA=$PWD/try-data

if [[ $(uname -s) == Darwin ]]; then
  python=python3
  hdiutil attach -nobrowse -mountpoint /tmp/tailsend dist-desktop/*.dmg >/dev/null
  cp -R /tmp/tailsend/*.app /Applications/
  codesign --verify --deep --strict --verbose=2 /Applications/TailSend.app
  app=$(find /Applications/TailSend.app/Contents/MacOS -type f | head -1)
  picture() { screencapture -x "dist-desktop/try/$1.png" || echo "no picture of $1"; }
else
  python=python
  TAILSEND_DATA=$(cygpath -w "$TAILSEND_DATA")
  installer=$(cygpath -w "$(ls "$PWD"/dist-desktop/*.exe)")
  webview() {
    ls "/c/Program Files (x86)/Microsoft/EdgeWebView/Application" 2>&1 || true
    powershell -Command "Get-ItemProperty -ErrorAction SilentlyContinue 'HKLM:\\SOFTWARE\\WOW6432Node\\Microsoft\\EdgeUpdate\\Clients\\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}','HKCU:\\Software\\Microsoft\\EdgeUpdate\\Clients\\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}' | Format-List pv,location" || true
  }
  echo "webview before:"; webview
  powershell -Command "Start-Process -Wait '$installer' -ArgumentList '/S'"
  echo "webview after:"; webview
  app=$(find "$(cygpath "$LOCALAPPDATA")" -iname 'tailsend.exe' -not -path '*/Temp/*' | head -1)
  picture() {
    powershell -Command "Add-Type -AssemblyName System.Windows.Forms,System.Drawing; \$b=[System.Windows.Forms.Screen]::PrimaryScreen.Bounds; \$i=New-Object System.Drawing.Bitmap \$b.Width,\$b.Height; [System.Drawing.Graphics]::FromImage(\$i).CopyFromScreen(0,0,0,0,\$i.Size); \$i.Save('dist-desktop/try/$1.png')"
  }
fi
echo "installed: $app"
test -x "$app"

"$python" - "$code" <<'PY'
import hashlib, json, os, pathlib, secrets, sys
data = pathlib.Path(os.environ["TAILSEND_DATA"])
files = data / "files"
share = data / "shares" / "1"
for folder in (files, share):
    folder.mkdir(parents=True, exist_ok=True)
content = secrets.token_bytes(5_000_000)
photo = pathlib.Path("crates/app/assets/photos/village.jpg").read_bytes()
offered = {"random.bin": (content, "application/octet-stream"), "Santorini.jpg": (photo, "image/jpeg")}
for name, (body, _) in offered.items():
    (files / name).write_bytes(body)
    print(name, hashlib.sha256(body).hexdigest())
(share / "share.json").write_text(json.dumps({
    "id": 1,
    "folder": {
        "name": "Desktop test",
        "files": [{"name": n, "size": len(b), "mime": m} for n, (b, m) in offered.items()],
        "cover": None, "sender": {"name": sys.platform, "photo": None}, "ends": None,
    },
    "uris": [str((files / name).resolve()) for name in offered],
    "key": list(secrets.token_bytes(32)), "preshared_key": list(secrets.token_bytes(32)),
    "code": sys.argv[1], "owner": secrets.token_hex(16),
}))
(data / "introduced").touch()
PY

file=$PWD/crates/app/assets/photos/pier.jpg log=$PWD/dist-desktop/try/log.txt
if [[ $(uname -s) == Darwin ]]; then
  # As a person opens it. Started any other way, a Mac would not send links to this copy.
  open --env TAILSEND_DATA="$TAILSEND_DATA" --stdout "$log" --stderr "$log" /Applications/TailSend.app --args "$file"
  sleep 25
  process=$(pgrep -x tailsend)
else
  "$app" "$file" > "$log" 2>&1 &
  process=$!
  sleep 25
fi
if ! kill -0 "$process" 2>/dev/null; then
  cat dist-desktop/try/log.txt
  if [[ $(uname -s) != Darwin ]]; then
    folder=$(ls -d "/c/Program Files (x86)/Microsoft/EdgeWebView/Application"/[0-9]* | tail -1)
    echo "second attempt with $folder"; ls "$folder" | head -40
    WEBVIEW2_BROWSER_EXECUTABLE_FOLDER=$(cygpath -w "$folder") RUST_BACKTRACE=1 "$app" > dist-desktop/try/log2.txt 2>&1 &
    process=$!
    sleep 25
    kill -0 "$process" && echo "the second attempt runs"
    head -c 3000 dist-desktop/try/log2.txt
  fi
fi
picture window
sleep "$seconds"
picture later
# What a browser does when someone presses "Open in the app". The running app has to come forward with
# the folder, here its own.
if [[ $(uname -s) == Darwin ]]; then
  open "tailsend://open/#$code"
else
  powershell -Command "Start-Process 'tailsend://open/#$code'"
fi
sleep 20
picture link
kill -0 "$process" && echo "still running"
cat dist-desktop/try/log.txt
kill "$process"
sleep 5

# A friend sends something while the window is closed. This computer's own folder belongs to the one
# who hears of it, and TAILSEND_DATA to the one who sends.
export TAILSEND_DATA=${TAILSEND_DATA/try-data/try-friend}
if [[ $(uname -s) == Darwin ]]; then
  own=$HOME/Library/Application\ Support/tailsend
  # `open` hands its own environment to the app.
  person() { env -u TAILSEND_DATA open -n --stdout "$log" --stderr "$log" "$@" /Applications/TailSend.app; }
  leave() { osascript -e 'tell application "TailSend" to quit'; }
  processes() { ps -axo pid,rss,args | grep "[M]acOS/tailsend"; cat ~/Library/LaunchAgents/dev.koulouris.tailsend.plist; }
  sender() { person --env TAILSEND_DATA="$TAILSEND_DATA"; }
  click() { person; }
else
  own=$(cygpath "$LOCALAPPDATA")/tailsend
  person() { (unset TAILSEND_DATA; "$app" >> "$log" 2>&1 &) }
  leave() { MSYS_NO_PATHCONV=1 taskkill /IM tailsend.exe; }
  processes() {
    powershell -Command "Get-CimInstance Win32_Process -Filter \"name='tailsend.exe'\" | Format-List ProcessId,WorkingSetSize,CommandLine; Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' | Format-List TailSend"
  }
  sender() { "$app" >> "$log" 2>&1 & }
  # What a click on the notification starts.
  click() { (unset TAILSEND_DATA; powershell -Command "Start-Process 'tailsend://open/'"); }
fi
export OWN=$own
[[ $(uname -s) == Darwin ]] || OWN=$(cygpath -w "$own")
"$python" - <<'PY'
import json, os, pathlib, secrets
letters = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz"
code = lambda: "".join(secrets.choice(letters) for _ in range(10))
here, there, token = code(), code(), secrets.token_hex(16)
photo = pathlib.Path("crates/app/assets/photos/village.jpg").resolve()
def settle(folder, name, mine_code, other, other_code, mine):
    folder.mkdir(parents=True, exist_ok=True)
    (folder / "introduced").touch()
    (folder / "profile.json").write_text(json.dumps({"name": name, "photo": None}))
    (folder / "friends.json").write_text(json.dumps({
        "code": mine_code, "owner": secrets.token_hex(16), "identity": secrets.token_hex(64),
        "me": {"name": name, "photo": None}, "mine": mine, "removed": [],
        "friends": [{"code": other_code, "person": {"name": other, "photo": None}, "bond": "Friends",
                     "token": token, "known": [token], "delivered": True, "offers": []}],
    }))
settle(pathlib.Path(os.environ["OWN"]), "Laptop", here, "Maria", there, {})
friend = pathlib.Path(os.environ["TAILSEND_DATA"])
settle(friend, "Maria", there, "Laptop", here, {"1": {"offer": None, "answers": {here: None}}})
(friend / "shares" / "1").mkdir(parents=True)
(friend / "shares" / "1" / "share.json").write_text(json.dumps({
    "id": 1,
    "folder": {"name": "Naxos", "files": [{"name": photo.name, "size": photo.stat().st_size, "mime": "image/jpeg"}],
               "cover": None, "sender": {"name": "Maria", "photo": None}, "ends": None},
    "uris": [str(photo)], "key": list(secrets.token_bytes(32)), "preshared_key": list(secrets.token_bytes(32)),
    "code": code(), "owner": secrets.token_hex(16),
}))
PY
person
sleep 20
echo "== open:"; processes || true
leave
sleep 12
echo "== closed:"; processes || true
picture closed
sender
heard=
for second in $(seq 150); do
  sleep 1
  if "$python" -c 'import json, os; raise SystemExit(not json.load(open(os.path.join(os.environ["OWN"], "friends.json")))["friends"][0]["offers"])' 2>/dev/null; then
    heard=$second
    break
  fi
done
echo "== heard after: ${heard:-never}"
sleep 2
picture notification
if [[ $(uname -s) != Darwin ]]; then
  # The machines of GitHub do not disturb, so it is only in the list.
  powershell -Command "Start-Process ms-actioncenter:"
  sleep 5
  picture notifications
  powershell -Command "(New-Object -ComObject WScript.Shell).SendKeys('{ESC}')"
fi
click
sleep 20
picture question
processes || true
cat "$log"
test -n "$heard"
