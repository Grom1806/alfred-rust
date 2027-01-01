#!/bin/sh
# Собрать программы видеокарты официальным компилятором Microsoft и записать, что из чего собрано.
#
#   Windows, Git Bash:  ./build.sh "/c/Program Files (x86)/Windows Kits/10/bin/<версия>/x64/fxc.exe"
#   Linux с Wine:       ./build.sh wine <папка>/fxc.exe
#
# Готовые *.dxbc лежат рядом, поэтому для обычной сборки компилятор не нужен. Тест
# tests/shaders.rs напомнит запустить этот файл, если исходник изменился, а программа нет.
set -eu
[ $# -gt 0 ] || { echo "укажи, чем запускать fxc.exe" >&2; exit 2; }
cd "$(dirname "$0")"

make() { # исходник, профиль, вход
    source=$1 profile=$2 entry=$3
    shift 3
    "$@" -nologo -WX -O3 -Qstrip_reflect -Qstrip_debug \
        -T "$profile" -E "$entry" -Fo "$entry.dxbc" "$source" >/dev/null
}

make dots.hlsl vs_5_0 dot_vs "$@"
make dots.hlsl ps_5_0 dot_ps "$@"
make veil.hlsl vs_5_0 fly_vs "$@"
make veil.hlsl ps_5_0 fly_ps "$@"
make veil.hlsl vs_5_0 cloth_vs "$@"
make veil.hlsl ps_5_0 cloth_ps "$@"

{
    for source in *.hlsl; do echo "$(tr -d '\r' <"$source" | sha1sum | cut -d' ' -f1)  $source"; done
    for ready in *.dxbc; do echo "$(sha1sum <"$ready" | cut -d' ' -f1)  $ready"; done
} >shaders.sha1
