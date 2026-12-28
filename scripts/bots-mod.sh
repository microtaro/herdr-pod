#!/usr/bin/env bash
# WSL. No arguments checks only. Installation is explicit and never overwrites another mod.
set -euo pipefail
cd "$(dirname "$0")/.."
mode=${1:---check}
case "$mode" in
  --check|--install) ;;
  *) echo "usage: $0 [--check|--install]" >&2; exit 2 ;;
esac
profile=$(wslpath -u "$(/mnt/c/Windows/System32/cmd.exe /d /c 'echo %USERPROFILE%' 2>/dev/null | tr -d '\r' | tail -1)")
app=${HERDR_APP_EXE:-"$profile/AppData/Local/Programs/herdr-app/herdr-app.exe"}
home=${HERDR_APP_HOME:-"$profile/.config/herdr-app"}
if [[ $home != /* ]]; then home=$(wslpath -u "$home"); fi
export HERDR_APP_HOME="$(wslpath -w "$home")"
export WSLENV="HERDR_APP_HOME/w:${WSLENV:-}"
dest="$home/mods/bots"
test -x "$app"
cli="$PWD/target/release/herdr-bots"
cargo build --release --locked
command -v hc
"$app" check "$(wslpath -w "$PWD/mods/bots")"
echo "配置先  $dest"
if [[ $mode == --check ]]; then exit 0; fi
if [[ -e $dest || -L $dest ]]; then echo "既存の bots があります。上書きしません。" >&2; exit 1; fi
mkdir -p "$home"
stage=$(mktemp -d "$home/.bots-stage.XXXXXXXX")
trap 'rm -rf -- "$stage"' EXIT
mkdir "$stage/bots"
cp -R LICENSE mods/bots/{*.js,mod.json,faces,outfits,icons,ORCA-LICENSE} "$stage/bots/"
"$cli" config > "$stage/bots/config.js"
"$app" check "$(wslpath -w "$stage/bots")"
rm -f "$stage/bots/gpui-kit.d.ts" "$stage/bots/jsconfig.json"
mkdir -p "$home/mods"
mv -Tn "$stage/bots" "$dest"
test ! -e "$stage/bots"
if [[ -f "$home/layouts/main.json" && ! -e "$home/layouts/bots.json" && ! -L "$home/layouts/bots.json" ]]; then
  if "$cli" layout < "$home/layouts/main.json" > "$stage/bots.json"; then
    mv -Tn "$stage/bots.json" "$home/layouts/bots.json"
    echo "左欄に組み込む場合はレイアウト bots に切り替えてください。"
  else
    echo "レイアウトの作成を見送りました。Bots はタブで利用できます。" >&2
  fi
fi
echo "コマンドパレットで「Bots を開く」を選択してください。"
