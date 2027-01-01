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

make() { # исходник, профиль, вход, имя готовой программы
    source=$1 profile=$2 entry=$3 name=$4
    shift 4
    "$@" -nologo -WX -O3 -Qstrip_reflect -Qstrip_debug \
        -T "$profile" -E "$entry" -Fo "$name.dxbc" "$source.hlsl" >/dev/null
}

make sim cs_5_0 main sim "$@"
for entry in body_vs edge_vs mark_vs shadow_vs; do make dots vs_5_0 $entry $entry "$@"; done
for entry in body_ps smooth_ps shadow_ps; do make dots ps_5_0 $entry $entry "$@"; done
make shadow vs_5_0 screen_vs screen_vs "$@"
for entry in blur_x_ps blur_y_ps cover_ps; do make shadow ps_5_0 $entry $entry "$@"; done
make sheet vs_5_0 sheet_vs sheet_vs "$@"
make sheet ps_5_0 sheet_ps sheet_ps "$@"
make note vs_5_0 note_vs note_vs "$@"
make note ps_5_0 note_ps note_ps "$@"

# Записать и исходники, и готовые программы: подмена или порча любого файла станет видна.
# Перевод строки в Windows другой, на смысл исходника он не влияет.
{
    for source in *.hlsl *.hlsli; do echo "$(tr -d '\r' <"$source" | sha1sum | cut -d' ' -f1)  $source"; done
    for ready in *.dxbc; do echo "$(sha1sum <"$ready" | cut -d' ' -f1)  $ready"; done
} >shaders.sha1
