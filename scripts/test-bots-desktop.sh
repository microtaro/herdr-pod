#!/usr/bin/env bash
# Isolate both sides. The user profile and the normal hc server are never selected.
set -euo pipefail
umask 077
cd "$(dirname "$0")/.."
: "${WSL_DISTRO_NAME:?Windows の WSL から実行してください}"
ps=/mnt/c/Windows/System32/WindowsPowerShell/v1.0/powershell.exe
profile=$(wslpath -u "$("$ps" -NoProfile -NonInteractive -Command '$env:USERPROFILE' | tr -d '\r')")
app=${HERDR_APP_EXE:-"$profile/AppData/Local/Programs/herdr-app/herdr-app.exe"}
core=$(readlink -f "$(command -v hc)")
test -x "$app" && test -x "$core" || exit 1
work=$(mktemp -d /tmp/herdr-bots-desktop.XXXXXXXX)
win=$(mktemp -d "$profile/AppData/Local/Temp/herdr-bots-test.XXXXXXXX")
export HERDR_APP_HOME="$(wslpath -w "$win")"
export XDG_STATE_HOME="$work/state" HC_SESSION="bots-test-${work##*.}" HERDR_APP_NO_UPDATE=1
export HERDR_BOTS_HOME="$work/data" CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$work/target}"
export WSLENV="HERDR_APP_HOME/w:HERDR_APP_NO_UPDATE/w:HC_SESSION:XDG_STATE_HOME:HERDR_BOTS_HOME"
unset HC_TERMINAL_SOCKET HC_TERMINAL_ID HC_SOCKET
mkdir "$work"/{inbox,state,project,data} "$win"/{mods,check}
echo "記録 $work"
echo "試験用 Herdr $win"
printf '%s\n' '{"frame.welcomed":"skipped"}' > "$win/shared.json"
launched=
finish(){
  touch "$work/inbox/stop"
  if [[ -n "$launched" && $win == */Temp/herdr-bots-test.* && "$HERDR_APP_HOME" == "$(wslpath -w "$win")" ]];then
    "$app" do window.close >/dev/null 2>&1 || true
    sleep 1
    HC_SESSION="bots-test-${work##*.}" "$core" server stop >/dev/null 2>&1 || true
  fi
}
trap finish EXIT
printf '#!/bin/bash\nexport HC_SESSION=%q XDG_STATE_HOME=%q HERDR_BOTS_HOME=%q\nunset HC_SOCKET HC_TERMINAL_SOCKET HC_TERMINAL_ID\nexec %q "$@"\n' \
  "$HC_SESSION" "$XDG_STATE_HOME" "$HERDR_BOTS_HOME" "$core" > "$work/core"
chmod 700 "$work/core"
node -e 'process.stdout.write(JSON.stringify({telemetry:false,updates:"off",appearance:"light",wsl:process.env.WSL_DISTRO_NAME,core:process.argv[1]}))' "$work/core" > "$win/settings.json"
cargo test --locked --offline --release --test cli --no-run --message-format=json > "$work/build.jsonl"
runner=$(node - "$work/build.jsonl" <<'NODE'
const lines=require("fs").readFileSync(process.argv[2],"utf8").trim().split("\n").map(s=>JSON.parse(s));
const exe=lines.find(msg=>msg.target?.name==="cli"&&msg.target.kind.includes("test")&&msg.executable);
if (!exe) throw Error("cli runner missing");
console.log(exe.executable);
NODE
)
for name in bots bots-test; do
  stage=$win/check/$name
  mkdir "$stage"
  if [[ $name == bots ]]; then
    cp -R LICENSE mods/bots/{*.js,mod.json,faces,outfits,ORCA-LICENSE} "$stage/"
    "$(dirname "$runner")/../herdr-bots" config > "$stage/config.js"
  else
    cp tests/desktop/{main.js,mod.json} "$stage/"
    node -e 'console.log("export const runner="+JSON.stringify(process.argv[1])+";\nexport const inbox="+JSON.stringify(process.argv[2])+";")' \
        "$runner" "$work/inbox" > "$stage/test-config.js"
  fi
  "$app" check "$(wslpath -w "$stage")"
  mv "$stage" "$win/mods/$name"
done
# A fresh home has its own app control socket. Refuse to drive another window.
if "$app" status >/dev/null 2>&1; then echo "試験用の空の設定を確認してください" >&2; exit 1; fi
"$app" > "$work/app.log" 2>&1 &
launched=$!
for i in {1..80};do
  if "$app" status >"$work/status.json" 2>/dev/null; then break; fi
  sleep .25
done
test -e "$win/herdr-app.sock"
"$app" do space.new "{\"name\":\"Bots Test\",\"folder\":\"$work/project\"}"
"$app" do tab.new '{"mod":"bots-test","name":"Bots 試験"}'
sleep 1
# Run each selected scenario through the test window.
setsid --wait env HERDR_BOTS_TEST_DESKTOP="$work/inbox" "$runner" --test-threads=5 "$@" |& tee "$work/test.log"
touch "$work/inbox/stop"
"$app" shot "$(wslpath -w "$win/verified.png")"
"$app" status >"$work/finished.json"
node - "$work" "$#" <<'NODE'
const fs=require("node:fs"), root=process.argv[2],d=root+"/inbox";
const files=fs.readdirSync(d);
const done=files.filter(k=>k.endsWith(".done")).map(k=>JSON.parse(fs.readFileSync(d+"/"+k)));
const success=done.filter(r=>r.ok), covered=new Set(success.map(r=>r.op));
const errors=JSON.parse(fs.readFileSync(root+"/finished.json")).errors;
if(files.filter(k=>k.endsWith(".claim")).length!==done.length)throw Error("unfinished calls");
if(errors.length||(process.argv[3]==="0"&&covered.size<143))throw Error("incomplete run");
console.log({total:done.length,success:success.length,covered:covered.size,errors:errors.length});
NODE
echo "実行記録 $work/test.log"
echo "Windows 画面 $win/verified.png"
