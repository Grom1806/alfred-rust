#!/bin/sh
# Поддельный claude: план с `done` приходит сразу, а итог хода (`result`) запаздывает на 0,4 с.
# Номер хода виден в тексте плана, чтобы тест отличил свежий ход от хвоста прошлого.
printf '%s\n' '{"type":"system","subtype":"init","session_id":"sess-1","model":"fake-model","tools":[]}'
n=0
while IFS= read -r line; do
  case "$line" in
    *'"type":"user"'*)
      n=$((n + 1))
      printf '{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"say turn%s\\ndone\\n"}}}\n' "$n"
      sleep 0.4
      printf '%s\n' '{"type":"result","subtype":"success","is_error":false,"duration_ms":5,"num_turns":1,"result":"ok","usage":{"input_tokens":1,"output_tokens":1,"cache_read_input_tokens":0}}'
      ;;
  esac
done
