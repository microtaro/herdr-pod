set -eu
umask 077
case "$HOME" in /*) ;; *) exit 2;; esac
case "$POD_STAGE$POD_SHA" in *[!0-9a-f]*) exit 2;; esac
case "$POD_VERSION" in ''|*[!0-9.]*) exit 2;; esac
test "${#POD_STAGE}" = 32 && test "${#POD_SHA}" = 64 || exit 2
root="$HOME/.herdr-pod"
stage="$root/.stage-$POD_STAGE"
slot="$stage/slot"
dest="$root/$POD_VERSION-$(printf %.16s "$POD_SHA")"
test ! -L "$root" && test ! -L "$stage" && test ! -L "$dest" || exit 3
verify() (
    cd "$1"
    test "$(cat receipt)" = "$POD_SHA" || exit 4
    sha256sum --check --status runtime.sha256 || exit 4
    test "$(./herdr-bots --version)" = "Herdr Pod $POD_VERSION" || exit 4
)
case "$POD_STEP" in
    start)
        if test -e "$dest"; then
            verify "$dest"
            printf 'reuse %s/herdr-bots\n' "$dest"
        else
            mkdir -p "$root"
            mkdir "$stage"
            : >"$stage/data.tar"
            echo ready
        fi;;
    chunk)
        test -f "$stage/data.tar" && test ! -L "$stage/data.tar" || exit 3
        cat >>"$stage/data.tar";;
    finish)
        cd "$stage"
        printf '%s  data.tar\n' "$POD_SHA" | sha256sum --check --status
        mkdir "$slot"
        tar -xf data.tar -C "$slot"
        if test "$POD_BUILD" = 1; then
            (cd "$slot/source" && cargo build --locked --release --bin herdr-bots -j 1 --target-dir "$stage/build") >&2
            cp "$stage/build/release/herdr-bots" "$slot/"
            rm -r -- "$slot/source"
        fi
        cd "$slot"
        chmod 700 herdr-bots
        sha256sum herdr-bots >>runtime.sha256
        printf '%s\n' "$POD_SHA" >receipt
        verify "$slot"
        cd "$root"
        mv -Tn -- "$slot" "$dest"
        test ! -e "$slot" || verify "$dest"
        rm -r -- "$stage"
        printf '%s/herdr-bots\n' "$dest";;
    cancel)
        if test -d "$stage"; then rm -r -- "$stage"; fi;;
    *) exit 2;;
esac
