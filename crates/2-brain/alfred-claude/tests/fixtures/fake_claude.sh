#!/bin/sh
# Поддельный claude для тестов: читает строки stdin, печатает заготовленный stream-json.
# Аргумент `--log <файл>` пишет строку "start <pid>" при каждом запуске.
log=""
while [ $# -gt 0 ]; do
  case "$1" in
    --log) log="$2"; shift 2 ;;
    *) shift ;;
  esac
done
[ -n "$log" ] && echo "start $$" >> "$log"
printf '%s\n' '{"type":"system","subtype":"init","session_id":"sess-1","model":"fake-model","tools":[]}'
n=0
endless=""
while IFS= read -r line; do
  case "$line" in
    *'говори без конца'*)
      endless=1
      printf '%s\n' '{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"press 1\n"}}}'
      ;;
    *'"type":"user"'*)
      n=$((n + 1))
      printf '{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"reply %d"},{"type":"tool_use","id":"tu%d","name":"Bash","input":{"command":"ls"}}]}}\n' "$n" "$n"
      printf '{"type":"result","subtype":"success","is_error":false,"duration_ms":%d,"num_turns":1,"result":"reply","usage":{"input_tokens":10,"output_tokens":%d,"cache_read_input_tokens":7}}\n' "$((n * 100))" "$n"
      ;;
    *'"interrupt"'*)
      printf '%s\n' '{"type":"control_response","response":{"subtype":"success"}}'
      [ -n "$endless" ] && printf '%s\n' '{"type":"result","subtype":"error_during_execution","is_error":true}'
      endless=""
      ;;
  esac
done
